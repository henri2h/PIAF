//! The notes, tokio side. Each joined note room gets a task that owns its
//! sync: it loads the note (local cache, then the room's events back to the
//! newest complete snapshot), applies new events as they arrive, sends local
//! edits (batched) and snapshots. Its document is shared with the editor
//! (`OpenNote`), which edits it directly on the UI thread.
//!
//! Loading also heals: what the local copy has that the room lacks (an edit
//! made while another device snapshotted without it) is sent again.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::Duration;

use eyeball_im::VectorDiff;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::event_cache::RoomEventCacheUpdate;
use matrix_sdk::ruma::events::AnyMessageLikeEventContent;
use matrix_sdk::ruma::exports::serde_json::{Value, json};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId};
use matrix_sdk::{Client, Room, RoomState};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;

use super::doc::{self, NoteDoc, Snapshots};
use super::presence::Presence;
use super::{ids, is_note};
use crate::utils::sync::RoomSubscription;

/// Local edits wait this long for more before they are sent as one event.
const BATCH: Duration = Duration::from_millis(700);
/// A snapshot after this many updates since the last one.
const SNAPSHOT_EVERY: usize = 50;
/// Events per page when looking back for a snapshot, and the most pages.
const PAGE: u16 = 50;
const MAX_PAGES: usize = 200;

/// A note in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteSummary {
    pub room_id: String,
    pub title: String,
    pub preview: String,
    /// Last change (ms), ours or a collaborator's.
    pub updated_ts: u64,
    /// Someone else is in the room, or invited.
    pub shared: bool,
    /// Who else (up to five, from the room's heroes: joined or invited).
    pub with: Vec<NotePerson>,
    /// How many others, joined or invited (`with` may name fewer).
    pub others: u64,
    /// How many of them haven't joined yet.
    pub invited: u64,
    pub pinned: bool,
    /// Its content arrived (else the title is still unknown).
    pub loaded: bool,
}

/// Someone a note is shared with.
#[derive(Clone, Debug, PartialEq)]
pub struct NotePerson {
    pub user_id: String,
    pub name: String,
}

/// The people a note is shared with, from its heroes (no request).
fn people(room: &Room) -> Vec<NotePerson> {
    room.clone_info()
        .heroes()
        .iter()
        .map(|h| NotePerson {
            user_id: h.user_id.to_string(),
            name: h
                .display_name
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| h.user_id.localpart().to_string()),
        })
        .collect()
}

/// A note someone shared with me, not joined yet.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteInvite {
    pub room_id: String,
    pub inviter: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotesSnapshot {
    pub version: u64,
    pub ready: bool,
    /// Pinned first, then the latest changed.
    pub notes: Arc<Vec<NoteSummary>>,
    pub invites: Vec<NoteInvite>,
}

static LIST: LazyLock<watch::Sender<NotesSnapshot>> =
    LazyLock::new(|| watch::Sender::new(NotesSnapshot::default()));
static RX: LazyLock<watch::Receiver<NotesSnapshot>> = LazyLock::new(|| LIST.subscribe());
static ENGINE: OnceLock<UnboundedSender<()>> = OnceLock::new();
static NOTES: LazyLock<Mutex<HashMap<OwnedRoomId, NoteEntry>>> = LazyLock::new(Default::default);

pub fn receiver() -> &'static watch::Receiver<NotesSnapshot> {
    &RX
}

/// Starts the notes (once per run; they then stay live).
pub fn start() {
    ENGINE.get_or_init(|| {
        let (tx, rx) = unbounded_channel();
        tokio::spawn(run(rx));
        let _ = tx.send(());
        tx
    });
}

/// Rescans the rooms (a note was just created, joined or left).
pub fn refresh() {
    start();
    if let Some(tx) = ENGINE.get() {
        let _ = tx.send(());
    }
}

/// A note's shared state: the document, and its task.
#[derive(Clone)]
struct NoteEntry {
    doc: Arc<Mutex<NoteDoc>>,
    tx: UnboundedSender<NoteMsg>,
    /// Bumped when the room changed the text (not for local edits).
    remote: watch::Receiver<u64>,
    summary: Arc<Mutex<NoteSummary>>,
}

enum NoteMsg {
    /// An update made by the editor (already applied to the document).
    Local(Vec<u8>),
    /// Send what is waiting now (the editor closes).
    Flush,
    /// The document changed outside the editor (a version restored): the
    /// editor takes it like a collaborator's change.
    Refresh,
}

/// A note opened by its page (editor or preview).
#[derive(Clone)]
pub struct OpenNote {
    pub room: Room,
    pub doc: Arc<Mutex<NoteDoc>>,
    /// The others see us here while the note is open (editor or preview).
    pub presence: Presence,
    /// Bumped when the room changed the text.
    pub remote: watch::Receiver<u64>,
    tx: UnboundedSender<NoteMsg>,
}

impl PartialEq for OpenNote {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.doc, &other.doc)
    }
}

impl OpenNote {
    /// Queues an update the editor made.
    pub fn local(&self, update: Vec<u8>) {
        let _ = self.tx.send(NoteMsg::Local(update));
    }

    pub fn flush(&self) {
        let _ = self.tx.send(NoteMsg::Flush);
    }

    /// Makes the text `text` again (an earlier version), as one edit of
    /// ours: synced like typing, and undoable.
    pub fn restore(&self, text: &str) {
        let update = {
            let mut doc = self.doc.lock().unwrap();
            let change = doc::diff(&doc.text(), text);
            doc.end_undo_step();
            doc.edit(&change)
        };
        if let Some(update) = update {
            self.local(update);
            let _ = self.tx.send(NoteMsg::Refresh);
        }
    }
}

/// The note in `room_id`, if it is a joined note.
pub fn open(room_id: &str) -> Option<OpenNote> {
    start();
    let room = crate::utils::matrix::get_room(room_id)?;
    if !is_note(&room) || room.state() != RoomState::Joined {
        return None;
    }
    let entry = entry(&room);
    Some(OpenNote {
        presence: super::presence::join(room.clone()),
        room,
        doc: entry.doc,
        remote: entry.remote,
        tx: entry.tx,
    })
}

/// Searches the text of every note (case ignored): the notes holding
/// `query`, by room id, with where (`doc::search_snippet`).
pub fn search(query: &str) -> HashMap<String, String> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return HashMap::new();
    }
    let docs: Vec<(String, Arc<Mutex<NoteDoc>>)> = NOTES
        .lock()
        .unwrap()
        .iter()
        .map(|(room_id, entry)| (room_id.to_string(), entry.doc.clone()))
        .collect();
    docs.into_iter()
        .filter_map(|(room_id, doc)| {
            let text = doc.lock().unwrap().text();
            Some((room_id, super::doc::search_snippet(&text, &query)?))
        })
        .collect()
}

/// The note's entry, its task started the first time.
fn entry(room: &Room) -> NoteEntry {
    let mut notes = NOTES.lock().unwrap();
    if let Some(entry) = notes.get(room.room_id()) {
        return entry.clone();
    }
    let (tx, rx) = unbounded_channel();
    let (remote_tx, remote) = watch::channel(0);
    let entry = NoteEntry {
        doc: Arc::new(Mutex::new(NoteDoc::new())),
        tx,
        remote,
        summary: Arc::new(Mutex::new(NoteSummary {
            room_id: room.room_id().to_string(),
            title: String::new(),
            preview: String::new(),
            updated_ts: 0,
            shared: false,
            with: Vec::new(),
            others: 0,
            invited: 0,
            pinned: false,
            loaded: false,
        })),
    };
    notes.insert(room.room_id().to_owned(), entry.clone());
    // Not the entry: it holds the sender, and the task ends when the last one goes.
    tokio::spawn(note_task(
        room.clone(),
        entry.doc.clone(),
        entry.summary.clone(),
        remote_tx,
        rx,
    ));
    entry
}

/// Keeps a task per joined note and republishes the list on room changes.
async fn run(mut rx: UnboundedReceiver<()>) {
    let Some(client) = crate::utils::matrix::CLIENT.get().cloned() else {
        return;
    };
    super::presence::listen(&client);
    let mut updates = client.subscribe_to_all_room_updates();
    loop {
        sync_rooms(&client);
        publish(&client);
        // Inviters' names need the store or the network: filled in afterwards.
        tokio::spawn(fill_inviters(client.clone()));
        tokio::select! {
            update = updates.recv() => {
                if matches!(update, Err(tokio::sync::broadcast::error::RecvError::Closed)) {
                    break;
                }
            }
            msg = rx.recv() => {
                if msg.is_none() {
                    break;
                }
            }
        }
        // Coalesce a burst of updates.
        tokio::time::sleep(Duration::from_millis(50)).await;
        while rx.try_recv().is_ok() {}
        while updates.try_recv().is_ok() {}
    }
}

/// Starts tasks for new note rooms, drops the ones left (their task ends).
fn sync_rooms(client: &Client) {
    let joined: HashSet<OwnedRoomId> = client
        .joined_rooms()
        .into_iter()
        .filter(is_note)
        .map(|room| {
            entry(&room);
            room.room_id().to_owned()
        })
        .collect();
    NOTES.lock().unwrap().retain(|id, _| joined.contains(id));
}

/// Publishes the list (pins and sharing from the rooms, the rest from the tasks).
fn publish(client: &Client) {
    let entries: Vec<(OwnedRoomId, NoteEntry)> = NOTES
        .lock()
        .unwrap()
        .iter()
        .map(|(id, e)| (id.clone(), e.clone()))
        .collect();
    let mut notes: Vec<NoteSummary> = entries
        .into_iter()
        .map(|(id, entry)| {
            let mut summary = entry.summary.lock().unwrap().clone();
            if let Some(room) = client.get_room(&id) {
                summary.pinned = room.is_favourite();
                // The joined count includes me.
                summary.invited = room.invited_members_count();
                summary.others = (room.joined_members_count() + summary.invited).saturating_sub(1);
                summary.shared = summary.others > 0;
                summary.with = if summary.shared {
                    people(&room)
                } else {
                    Vec::new()
                };
            }
            summary
        })
        .collect();
    notes.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then(b.updated_ts.cmp(&a.updated_ts))
            .then(a.room_id.cmp(&b.room_id))
    });
    let invites = client
        .invited_rooms()
        .into_iter()
        .filter(is_note)
        .map(|room| NoteInvite {
            room_id: room.room_id().to_string(),
            inviter: String::new(),
        })
        .collect();
    LIST.send_if_modified(|list| {
        let notes = Arc::new(notes);
        if list.ready && *list.notes == *notes && list.invites == invites {
            return false;
        }
        list.version += 1;
        list.ready = true;
        list.notes = notes;
        list.invites = invites;
        true
    });
}

async fn fill_inviters(client: Client) {
    let mut names = HashMap::new();
    for room in client.invited_rooms().into_iter().filter(is_note) {
        let Ok(details) = room.invite_details().await else {
            continue;
        };
        let name = details
            .inviter
            .and_then(|m| m.display_name().map(str::to_string))
            .unwrap_or_else(|| details.inviter_id.to_string());
        names.insert(room.room_id().to_string(), name);
    }
    LIST.send_if_modified(|list| {
        let mut changed = false;
        for invite in &mut list.invites {
            if let Some(name) = names.get(&invite.room_id)
                && invite.inviter != *name
            {
                invite.inviter = name.clone();
                changed = true;
            }
        }
        if changed {
            list.version += 1;
        }
        changed
    });
}

/// Refreshes one note's row (its task changed the text).
fn publish_summary(doc: &Mutex<NoteDoc>, summary: &Mutex<NoteSummary>, ts: Option<u64>) {
    let text = doc.lock().unwrap().text();
    let (title, preview) = doc::title_and_preview(&text);
    {
        let mut summary = summary.lock().unwrap();
        summary.title = title;
        summary.preview = preview;
        summary.loaded = true;
        if let Some(ts) = ts {
            summary.updated_ts = summary.updated_ts.max(ts);
        }
    }
    if let Some(client) = crate::utils::matrix::CLIENT.get() {
        publish(client);
    }
}

/// What the task knows of the room's events.
#[derive(Default)]
struct RoomLog {
    seen: HashSet<OwnedEventId>,
    snapshots: Snapshots,
    /// The room's events alone (no local cache): what the room has.
    room_doc: NoteDoc,
    /// A complete snapshot was found (no need to look further back).
    found_snapshot: bool,
    latest_ts: u64,
}

/// What one event did.
#[derive(Default)]
struct Applied {
    text_changed: bool,
    /// An update event (counts towards the next snapshot).
    update: bool,
    /// A snapshot completed.
    snapshot: bool,
    /// Someone else joined: they can't decrypt older events, so send them a snapshot.
    joined: bool,
}

impl RoomLog {
    fn apply(&mut self, doc: &Mutex<NoteDoc>, event: &TimelineEvent, me: &str) -> Applied {
        let mut out = Applied::default();
        let Some(event_id) = event.event_id().map(ToOwned::to_owned) else {
            return out;
        };
        if self.seen.contains(&event_id) {
            return out;
        }
        let raw = event.raw();
        let Ok(Some(event_type)) = raw.get_field::<String>("type") else {
            return out;
        };
        let content: Value = raw
            .get_field("content")
            .ok()
            .flatten()
            .unwrap_or(Value::Null);
        let ts = event.timestamp().map(|t| u64::from(t.0)).unwrap_or(0);
        let apply_bytes = |bytes: &[u8]| {
            let _ = self.room_doc.apply(bytes);
            match doc.lock().unwrap().apply(bytes) {
                Ok(changed) => changed,
                Err(e) => {
                    tracing::warn!("notes: bad update in {event_id}: {e}");
                    false
                }
            }
        };
        match event_type.as_str() {
            ids::UPDATE => {
                if let Some(bytes) = content["update"].as_str().and_then(doc::decode) {
                    out.text_changed = apply_bytes(&bytes);
                    out.update = true;
                }
            }
            ids::SNAPSHOT => {
                let field = |name: &str| content[name].as_u64().map(|v| v as usize);
                if let (Some(id), Some(seq), Some(count), Some(data)) = (
                    content["snapshot"].as_str(),
                    field("seq"),
                    field("count"),
                    content["data"].as_str().and_then(doc::decode),
                ) && let Some(state) = self.snapshots.add(id, seq, count, data)
                {
                    out.text_changed = apply_bytes(&state);
                    out.snapshot = true;
                    self.found_snapshot = true;
                }
            }
            "m.room.member" => {
                let state_key = raw.get_field::<String>("state_key").ok().flatten();
                // A join, not a name or avatar change.
                let before: Value = raw
                    .get_field("unsigned")
                    .ok()
                    .flatten()
                    .unwrap_or(Value::Null);
                out.joined = content["membership"] == "join"
                    && before["prev_content"]["membership"] != "join"
                    && state_key.as_deref() != Some(me);
            }
            // Not decrypted yet: left unseen, the event cache replaces it
            // once decrypted.
            "m.room.encrypted" => return out,
            _ => {}
        }
        if out.update || out.snapshot {
            self.latest_ts = self.latest_ts.max(ts);
        }
        self.seen.insert(event_id);
        out
    }
}

/// Updates since the newest complete snapshot, in timeline order.
fn updates_since_snapshot(events: &[TimelineEvent]) -> usize {
    let mut snapshots = Snapshots::default();
    let mut count = 0;
    for event in events {
        let raw = event.raw();
        match raw.get_field::<String>("type").ok().flatten().as_deref() {
            Some(ids::UPDATE) => count += 1,
            Some(ids::SNAPSHOT) => {
                let content: Value = raw
                    .get_field("content")
                    .ok()
                    .flatten()
                    .unwrap_or(Value::Null);
                let field = |name: &str| content[name].as_u64().map(|v| v as usize);
                if let (Some(id), Some(seq), Some(n)) =
                    (content["snapshot"].as_str(), field("seq"), field("count"))
                    && snapshots.add(id, seq, n, Vec::new()).is_some()
                {
                    count = 0;
                }
            }
            _ => {}
        }
    }
    count
}

fn cache_key(room_id: &OwnedRoomId) -> Vec<u8> {
    format!("piaf.note.{room_id}").into_bytes()
}

async fn load_cache(client: &Client, room_id: &OwnedRoomId) -> Option<Vec<u8>> {
    client
        .state_store()
        .get_custom_value(&cache_key(room_id))
        .await
        .ok()
        .flatten()
}

async fn save_cache(client: &Client, room_id: &OwnedRoomId, doc: &Mutex<NoteDoc>) {
    let state = doc.lock().unwrap().state();
    if let Err(e) = client
        .state_store()
        .set_custom_value_no_read(&cache_key(room_id), state)
        .await
    {
        tracing::warn!("notes: can't save {room_id} locally: {e}");
    }
}

/// Removes a note's local copy (deleted or left).
pub async fn forget_cache(client: &Client, room_id: &OwnedRoomId) {
    let _ = client
        .state_store()
        .remove_custom_value(&cache_key(room_id))
        .await;
}

fn raw_content(value: Value) -> Raw<AnyMessageLikeEventContent> {
    Raw::from_json_string(value.to_string()).expect("valid JSON")
}

async fn send(room: &Room, event_type: &str, content: Value) {
    // A viewer's: the server would refuse it (and the queue stop).
    if !super::settings::can_edit(room).await {
        return;
    }
    if let Err(e) = room
        .send_queue()
        .send_raw(raw_content(content), event_type.to_string())
        .await
    {
        tracing::warn!("notes: can't queue {event_type}: {e}");
    }
}

async fn send_snapshot(room: &Room, doc: &Mutex<NoteDoc>) {
    let state = doc.lock().unwrap().state();
    let chunks = doc::chunks(&state);
    let id = format!("{}-{}", crate::utils::now_ms(), rand::random::<u32>());
    let count = chunks.len();
    for (seq, data) in chunks.into_iter().enumerate() {
        send(
            room,
            ids::SNAPSHOT,
            json!({ "snapshot": id, "seq": seq, "count": count, "data": data }),
        )
        .await;
    }
}

/// New events in an event cache update.
fn added_events(update: RoomEventCacheUpdate) -> Vec<TimelineEvent> {
    let RoomEventCacheUpdate::UpdateTimelineEvents(diffs) = update else {
        return Vec::new();
    };
    let mut events = Vec::new();
    for diff in diffs.diffs {
        match diff {
            VectorDiff::Append { values } | VectorDiff::Reset { values } => events.extend(values),
            VectorDiff::PushBack { value }
            | VectorDiff::PushFront { value }
            | VectorDiff::Insert { value, .. }
            | VectorDiff::Set { value, .. } => events.push(value),
            _ => {}
        }
    }
    events
}

async fn note_task(
    room: Room,
    doc: Arc<Mutex<NoteDoc>>,
    summary: Arc<Mutex<NoteSummary>>,
    remote: watch::Sender<u64>,
    mut rx: UnboundedReceiver<NoteMsg>,
) {
    let client = room.client();
    let room_id = room.room_id().to_owned();
    let me = client.user_id().map(|u| u.to_string()).unwrap_or_default();
    // Live updates for every note (20 events per update, no gaps).
    let _subscription: Option<RoomSubscription> =
        crate::utils::sync::subscribe_room(room_id.as_str());

    if let Some(state) = load_cache(&client, &room_id).await {
        let _ = doc.lock().unwrap().apply(&state);
        publish_summary(&doc, &summary, None);
    }

    // Idempotent; the room list service has usually done it already.
    if let Err(e) = client.event_cache().subscribe() {
        tracing::warn!("notes: event cache unavailable: {e}");
    }
    let (cache, _drop_handles) = match room.event_cache().await {
        Ok(cache) => cache,
        Err(e) => {
            tracing::warn!("notes: no event cache for {room_id}: {e}");
            return;
        }
    };
    let (events, mut updates) = match cache.subscribe().await {
        Ok(sub) => sub,
        Err(e) => {
            tracing::warn!("notes: can't read {room_id}: {e}");
            return;
        }
    };

    // ── Load: back to the newest complete snapshot ──────────────────────────
    let mut log = RoomLog::default();
    let mut ordered = events;
    for event in &ordered {
        log.apply(&doc, event, &me);
    }
    let mut pages = 0;
    let mut reached_start = false;
    while !log.found_snapshot && pages < MAX_PAGES {
        pages += 1;
        match cache.pagination().run_backwards_once(PAGE).await {
            Ok(outcome) => {
                // Newest first: put them back in timeline order.
                let mut older = outcome.events;
                older.reverse();
                for event in &older {
                    log.apply(&doc, event, &me);
                }
                older.append(&mut ordered);
                ordered = older;
                if outcome.reached_start {
                    reached_start = true;
                    break;
                }
            }
            Err(e) => {
                tracing::warn!("notes: can't page back {room_id}: {e}");
                break;
            }
        }
    }
    let mut since_snapshot = updates_since_snapshot(&ordered);
    drop(ordered);
    tracing::debug!(target: "piaf::notes", pages, since_snapshot, "note loaded");

    // What only this device has (edits the room never got, or lost to a
    // concurrent snapshot) is sent again.
    // Only against a complete load: a partial one (offline) would resend all.
    let complete = log.found_snapshot || reached_start;
    let missing = complete
        .then(|| doc.lock().unwrap().missing_from(&log.room_doc))
        .flatten();
    let mut pending: Vec<Vec<u8>> = missing.into_iter().collect();
    let mut deadline = (!pending.is_empty()).then(tokio::time::Instant::now);
    let ts = (log.latest_ts > 0).then_some(log.latest_ts);
    publish_summary(&doc, &summary, ts);
    remote.send_modify(|v| *v += 1);
    save_cache(&client, &room_id, &doc).await;

    // ── Live ────────────────────────────────────────────────────────────────
    loop {
        let sleep = async {
            match deadline {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        let mut flush = false;
        tokio::select! {
            msg = rx.recv() => match msg {
                Some(NoteMsg::Local(update)) => {
                    pending.push(update);
                    deadline.get_or_insert_with(|| tokio::time::Instant::now() + BATCH);
                    publish_summary(&doc, &summary, Some(crate::utils::now_ms()));
                }
                Some(NoteMsg::Flush) => flush = !pending.is_empty(),
                Some(NoteMsg::Refresh) => remote.send_modify(|v| *v += 1),
                // The note was left or deleted.
                None => break,
            },
            update = updates.recv() => match update {
                Ok(update) => {
                    let mut changed = false;
                    let mut joined = false;
                    for event in added_events(update) {
                        let applied = log.apply(&doc, &event, &me);
                        changed |= applied.text_changed;
                        joined |= applied.joined;
                        if applied.snapshot {
                            since_snapshot = 0;
                        } else if applied.update {
                            since_snapshot += 1;
                        }
                    }
                    if changed {
                        remote.send_modify(|v| *v += 1);
                        publish_summary(&doc, &summary, Some(log.latest_ts));
                        save_cache(&client, &room_id, &doc).await;
                    }
                    if joined {
                        tracing::debug!(target: "piaf::notes", "member joined: snapshot");
                        send_snapshot(&room, &doc).await;
                        since_snapshot = 0;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    // Missed some: everything in memory again (seen ones are skipped).
                    if let Ok(events) = cache.events().await {
                        let mut changed = false;
                        for event in &events {
                            changed |= log.apply(&doc, event, &me).text_changed;
                        }
                        if changed {
                            remote.send_modify(|v| *v += 1);
                            publish_summary(&doc, &summary, Some(log.latest_ts));
                        }
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            },
            _ = sleep => flush = true,
        }
        if flush {
            deadline = None;
            if let Some(update) = doc::merge(&std::mem::take(&mut pending)) {
                // Updates are counted as they come back from the server
                // (everyone's, not only ours).
                if update.len() > doc::CHUNK_BYTES || since_snapshot >= SNAPSHOT_EVERY {
                    // Too big for one event (a long paste): the whole note, in chunks.
                    send_snapshot(&room, &doc).await;
                    since_snapshot = 0;
                } else {
                    send(
                        &room,
                        ids::UPDATE,
                        json!({ "update": doc::encode(&update) }),
                    )
                    .await;
                }
                save_cache(&client, &room_id, &doc).await;
            }
        }
    }
    // Edits typed just before the room went away.
    if let Some(update) = doc::merge(&pending)
        && room.state() == RoomState::Joined
    {
        send(
            &room,
            ids::UPDATE,
            json!({ "update": doc::encode(&update) }),
        )
        .await;
    }
}
