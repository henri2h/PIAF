//! A note's earlier versions, rebuilt from its room: the snapshots (whole
//! states) and the updates between them, read back from the server. One
//! version per editing session (edits less than [`SESSION_GAP_MS`] apart),
//! with who made it. Read only when asked (the history sheet): the engine
//! itself only goes back to the newest snapshot.
//!
//! Without the room's start (more than [`MAX_EVENTS`] events, or history
//! not visible from before joining) versions begin at the oldest complete
//! snapshot read.

use std::collections::{BTreeSet, HashMap};

use matrix_sdk::room::MessagesOptions;
use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::exports::serde_json::Value;

use super::doc::{self, NoteDoc, Snapshots};
use super::ids;

/// Events per request, and the most read.
const PAGE: u32 = 100;
const MAX_EVENTS: usize = 5000;
/// Edits further apart than this start a new version.
const SESSION_GAP_MS: u64 = 10 * 60 * 1000;

#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    /// The session's last edit (ms).
    pub ts: u64,
    /// Who edited (display names); empty for the state a snapshot started
    /// from.
    pub authors: Vec<String>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct History {
    /// Newest first: the first is the note as it is now (in the room).
    pub versions: Vec<Version>,
    /// Back to the note's creation.
    pub complete: bool,
}

/// One of the note's events, oldest first.
struct Step {
    ts: u64,
    sender: String,
    kind: StepKind,
}

enum StepKind {
    Update(Vec<u8>),
    Chunk {
        id: String,
        seq: usize,
        count: usize,
        data: Vec<u8>,
    },
}

/// Reads the note's events from the server and rebuilds its versions.
pub async fn load(room_id: String) -> Result<History, String> {
    let room = crate::utils::matrix::get_room(&room_id).ok_or("unknown note")?;
    let mut steps = Vec::new();
    let mut from = None;
    let mut read = 0;
    let mut complete = false;
    loop {
        let mut options = MessagesOptions::backward();
        options.limit = PAGE.into();
        options.from = from.take();
        let page = room.messages(options).await.map_err(|e| e.to_string())?;
        read += page.chunk.len();
        steps.extend(page.chunk.iter().filter_map(step));
        match page.end {
            Some(end) if !page.chunk.is_empty() => from = Some(end),
            _ => {
                complete = true;
                break;
            }
        }
        if read >= MAX_EVENTS {
            break;
        }
    }
    steps.reverse();
    let mut versions = build(&steps, complete);
    // Names, once per person.
    let mut names: HashMap<String, String> = HashMap::new();
    for version in &mut versions {
        for author in &mut version.authors {
            if !names.contains_key(author.as_str()) {
                let name = match UserId::parse(author.as_str()) {
                    Ok(user_id) => crate::utils::matrix::member_name(&room, &user_id).await,
                    Err(_) => author.clone(),
                };
                names.insert(author.clone(), name);
            }
            *author = names[author.as_str()].clone();
        }
    }
    Ok(History { versions, complete })
}

/// A note event (decrypted), else `None`.
fn step(event: &matrix_sdk::deserialized_responses::TimelineEvent) -> Option<Step> {
    let raw = event.raw();
    let event_type = raw.get_field::<String>("type").ok()??;
    let sender = raw.get_field::<String>("sender").ok()??;
    let content: Value = raw.get_field("content").ok()??;
    let ts = event.timestamp().map(|t| u64::from(t.0)).unwrap_or(0);
    let kind = match event_type.as_str() {
        ids::UPDATE => StepKind::Update(doc::decode(content["update"].as_str()?)?),
        ids::SNAPSHOT => StepKind::Chunk {
            id: content["snapshot"].as_str()?.to_string(),
            seq: content["seq"].as_u64()? as usize,
            count: content["count"].as_u64()? as usize,
            data: doc::decode(content["data"].as_str()?)?,
        },
        _ => return None,
    };
    Some(Step { ts, sender, kind })
}

/// Replays the steps (oldest first): a version at the end of each session,
/// newest first. `from_start`: the first step is the note's first; else
/// replay starts at the first complete snapshot.
fn build(steps: &[Step], from_start: bool) -> Vec<Version> {
    let mut doc = from_start.then(NoteDoc::new);
    let mut snapshots = Snapshots::default();
    let mut versions: Vec<Version> = Vec::new();
    let mut authors = BTreeSet::new();
    let mut last_ts = 0;
    let mut pending = false;
    for step in steps {
        if let Some(current) = &doc
            && pending
            && step.ts.saturating_sub(last_ts) > SESSION_GAP_MS
            && matches!(step.kind, StepKind::Update(_))
        {
            versions.push(Version {
                ts: last_ts,
                authors: std::mem::take(&mut authors).into_iter().collect(),
                text: current.text(),
            });
            pending = false;
        }
        match &step.kind {
            StepKind::Update(update) => {
                let Some(current) = &doc else {
                    continue;
                };
                if current.apply(update).unwrap_or(false) {
                    authors.insert(step.sender.clone());
                    pending = true;
                }
                last_ts = step.ts;
            }
            StepKind::Chunk {
                id,
                seq,
                count,
                data,
            } => {
                let Some(state) = snapshots.add(id, *seq, *count, data.clone()) else {
                    continue;
                };
                match &doc {
                    Some(current) => pending |= current.apply(&state).unwrap_or(false),
                    // The base: what came before isn't known.
                    None => {
                        doc = Some(NoteDoc::from_state(&state));
                        pending = true;
                    }
                }
                last_ts = last_ts.max(step.ts);
            }
        }
    }
    if let Some(current) = &doc
        && (pending || versions.is_empty())
    {
        versions.push(Version {
            ts: last_ts,
            authors: authors.into_iter().collect(),
            text: current.text(),
        });
    }
    // Sessions that ended where they began.
    versions.dedup_by(|later, earlier| later.text == earlier.text);
    versions.reverse();
    versions
}
