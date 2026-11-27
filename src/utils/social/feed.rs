//! The feed: the posts of every followed profile and group, newest first.
//!
//! Each social room gets an SDK timeline (from the event cache on disk, kept
//! live by a room subscription; threaded comments hidden like in a room).
//! Their posts are merged by time. A room whose loaded history stops early
//! would leave a hole in the middle of the feed, so posts show only down to
//! the *watermark*: the newest "oldest loaded event" of the rooms that still
//! have older history. Loading more pages back just those rooms.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::Instant;

use futures::StreamExt;
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId};
use matrix_sdk_ui::timeline::{
    RoomExt, Timeline, TimelineEventItemId, TimelineFocus, TimelineItem,
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::watch;

use super::SocialKind;
use crate::logging::PERF;
use crate::utils::sync::RoomSubscription;
use crate::utils::timeline_diff::apply_diff;

/// Events requested per room when paging back.
const PAGE_EVENTS: u16 = 20;
/// Posts the feed tries to have loaded at first, and more per "load more".
const PAGE_POSTS: usize = 15;

/// A post in the feed.
#[derive(Clone)]
pub struct FeedPost {
    pub room_id: String,
    pub kind: SocialKind,
    pub item: Arc<TimelineItem>,
    pub ts: u64,
}

impl PartialEq for FeedPost {
    /// The SDK replaces an item's `Arc` when it changes (reactions, edits).
    fn eq(&self, other: &Self) -> bool {
        self.room_id == other.room_id && Arc::ptr_eq(&self.item, &other.item)
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct FeedSnapshot {
    pub version: u64,
    pub posts: Arc<Vec<FeedPost>>,
    /// Built at least once.
    pub ready: bool,
    /// Older posts may exist (a room isn't at its start).
    pub has_more: bool,
    pub loading: bool,
    /// Followed profiles and groups (the feed's empty state).
    pub rooms: usize,
    /// Profiles and groups I'm invited to follow (they're not chats).
    pub invites: Vec<String>,
}

static FEED: LazyLock<watch::Sender<FeedSnapshot>> =
    LazyLock::new(|| watch::Sender::new(FeedSnapshot::default()));
static RX: LazyLock<watch::Receiver<FeedSnapshot>> = LazyLock::new(|| FEED.subscribe());
static ACTIONS: OnceLock<UnboundedSender<Msg>> = OnceLock::new();

pub fn receiver() -> &'static watch::Receiver<FeedSnapshot> {
    &RX
}

/// Starts the feed (once per run; it then stays live).
pub fn start() {
    ACTIONS.get_or_init(|| {
        let (tx, rx) = unbounded_channel();
        tokio::spawn(run(tx.clone(), rx));
        tx
    });
}

/// More posts, further back.
pub fn load_more() {
    send(Msg::LoadMore);
}

/// Likes (👍) or unlikes a post. Starts the feed if needed (a profile opened
/// before the Feed tab): it runs the like once the room's timeline is built.
pub fn toggle_like(room_id: &str, event_id: &str) {
    if let (Ok(room_id), Ok(event_id)) = (
        OwnedRoomId::try_from(room_id),
        OwnedEventId::try_from(event_id),
    ) {
        start();
        send(Msg::ToggleLike(room_id, event_id));
    }
}

/// Votes `answers` (ids; empty withdraws the vote) in a poll posted in `room_id`.
pub fn vote(room_id: &str, poll_id: &str, answers: Vec<String>) {
    if let (Ok(room_id), Ok(poll_id)) = (
        OwnedRoomId::try_from(room_id),
        OwnedEventId::try_from(poll_id),
    ) {
        start();
        send(Msg::Vote(room_id, poll_id, answers));
    }
}

fn send(msg: Msg) {
    if let Some(tx) = ACTIONS.get() {
        let _ = tx.send(msg);
    }
}

enum Msg {
    LoadMore,
    ToggleLike(OwnedRoomId, OwnedEventId),
    Vote(OwnedRoomId, OwnedEventId, Vec<String>),
    RoomsChanged,
    Diffs(OwnedRoomId, Vec<eyeball_im::VectorDiff<Arc<TimelineItem>>>),
    Paginated(OwnedRoomId, bool),
}

struct RoomFeed {
    kind: SocialKind,
    timeline: Arc<Timeline>,
    items: Vec<Arc<TimelineItem>>,
    at_start: bool,
    paginating: bool,
    /// Keeps the room synced with enough events per update.
    _subscription: Option<RoomSubscription>,
    forward: tokio::task::JoinHandle<()>,
}

impl Drop for RoomFeed {
    fn drop(&mut self) {
        self.forward.abort();
    }
}

async fn run(tx: UnboundedSender<Msg>, mut rx: tokio::sync::mpsc::UnboundedReceiver<Msg>) {
    let Some(client) = crate::utils::matrix::CLIENT.get().cloned() else {
        return;
    };
    {
        let tx = tx.clone();
        let mut updates = client.subscribe_to_all_room_updates();
        tokio::spawn(async move {
            while let Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) =
                updates.recv().await
            {
                if tx.send(Msg::RoomsChanged).is_err() {
                    break;
                }
            }
        });
    }
    let mut rooms: HashMap<OwnedRoomId, RoomFeed> = HashMap::new();
    let mut wanted = PAGE_POSTS;
    let mut version = 0;
    sync_rooms(&client, &mut rooms, &tx).await;
    let mut shown = publish(&client, &rooms, &mut version, true);
    fill(&mut rooms, &tx, shown, wanted);

    while let Some(first) = rx.recv().await {
        // Handles everything queued before publishing once.
        let mut batch = vec![first];
        while let Ok(more) = rx.try_recv() {
            batch.push(more);
        }
        let mut rooms_changed = false;
        for msg in batch {
            match msg {
                Msg::LoadMore => wanted = shown + PAGE_POSTS,
                Msg::ToggleLike(room_id, event_id) => {
                    if let Some(room) = rooms.get(&room_id) {
                        let timeline = room.timeline.clone();
                        tokio::spawn(async move {
                            let id = TimelineEventItemId::EventId(event_id);
                            if let Err(e) = timeline.toggle_reaction(&id, super::ids::LIKE).await {
                                tracing::warn!("feed: like failed: {e}");
                            }
                        });
                    }
                }
                Msg::Vote(room_id, poll_id, answers) => {
                    use matrix_sdk::ruma::events::poll::unstable_response::UnstablePollResponseEventContent;
                    if let Some(room) = rooms.get(&room_id) {
                        let timeline = room.timeline.clone();
                        tokio::spawn(async move {
                            let vote = UnstablePollResponseEventContent::new(answers, poll_id);
                            if let Err(e) = timeline.send(vote.into()).await {
                                tracing::warn!("feed: vote failed: {e}");
                            }
                        });
                    }
                }
                Msg::RoomsChanged => rooms_changed = true,
                Msg::Diffs(room_id, diffs) => {
                    if let Some(room) = rooms.get_mut(&room_id) {
                        for diff in diffs {
                            apply_diff(&mut room.items, diff);
                        }
                    }
                }
                Msg::Paginated(room_id, hit_start) => {
                    if let Some(room) = rooms.get_mut(&room_id) {
                        room.paginating = false;
                        room.at_start |= hit_start;
                    }
                }
            }
        }
        if rooms_changed {
            sync_rooms(&client, &mut rooms, &tx).await;
        }
        shown = publish(&client, &rooms, &mut version, false);
        fill(&mut rooms, &tx, shown, wanted);
    }
}

/// Follows the joined social rooms: new ones get a timeline, left ones go.
async fn sync_rooms(
    client: &matrix_sdk::Client,
    rooms: &mut HashMap<OwnedRoomId, RoomFeed>,
    tx: &UnboundedSender<Msg>,
) {
    let joined: Vec<(matrix_sdk::Room, SocialKind)> = client
        .joined_rooms()
        .into_iter()
        .filter_map(|room| SocialKind::of(&room).map(|kind| (room, kind)))
        .collect();
    let ids: HashSet<OwnedRoomId> = joined.iter().map(|(r, _)| r.room_id().to_owned()).collect();
    rooms.retain(|id, _| ids.contains(id));
    let new: Vec<_> = joined
        .into_iter()
        .filter(|(room, _)| !rooms.contains_key(room.room_id()))
        .collect();
    if new.is_empty() {
        return;
    }
    let started = Instant::now();
    let count = new.len();
    let built = futures::future::join_all(new.into_iter().map(|(room, kind)| {
        let tx = tx.clone();
        async move {
            let timeline = room
                .timeline_builder()
                .with_focus(TimelineFocus::Live {
                    hide_threaded_events: true,
                })
                .build()
                .await
                .ok()?;
            let timeline = Arc::new(timeline);
            let (items, mut stream) = timeline.subscribe().await;
            let room_id = room.room_id().to_owned();
            let forward = {
                let (tx, room_id) = (tx.clone(), room_id.clone());
                tokio::spawn(async move {
                    while let Some(diffs) = stream.next().await {
                        if tx.send(Msg::Diffs(room_id.clone(), diffs)).is_err() {
                            break;
                        }
                    }
                })
            };
            Some((
                room_id.clone(),
                RoomFeed {
                    kind,
                    timeline,
                    items: items.into_iter().collect(),
                    at_start: false,
                    paginating: false,
                    _subscription: crate::utils::sync::subscribe_room(room_id.as_str()),
                    forward,
                },
            ))
        }
    }))
    .await;
    rooms.extend(built.into_iter().flatten());
    tracing::debug!(target: PERF, ms = started.elapsed().as_millis() as u64, rooms = count, "feed: timelines built");
}

/// Pages back the rooms holding the feed back, while fewer than `wanted`
/// posts show.
fn fill(
    rooms: &mut HashMap<OwnedRoomId, RoomFeed>,
    tx: &UnboundedSender<Msg>,
    shown: usize,
    wanted: usize,
) {
    if shown >= wanted || rooms.values().any(|r| r.paginating) {
        return;
    }
    let ids: Vec<&OwnedRoomId> = rooms.keys().collect();
    let loaded: Vec<Loaded<()>> = ids
        .iter()
        .map(|id| loaded_of(&rooms[*id], |_| ()))
        .collect();
    let limiting: Vec<OwnedRoomId> = merge(loaded)
        .limiting
        .into_iter()
        .map(|i| ids[i].clone())
        .collect();
    for room_id in limiting {
        let Some(room) = rooms.get_mut(&room_id) else {
            continue;
        };
        room.paginating = true;
        let (timeline, tx) = (room.timeline.clone(), tx.clone());
        tokio::spawn(async move {
            let hit_start = timeline
                .paginate_backwards(PAGE_EVENTS)
                .await
                .unwrap_or(true);
            let _ = tx.send(Msg::Paginated(room_id, hit_start));
        });
    }
}

/// Publishes the merged feed; returns how many posts it shows.
fn publish(
    client: &matrix_sdk::Client,
    rooms: &HashMap<OwnedRoomId, RoomFeed>,
    version: &mut u64,
    first: bool,
) -> usize {
    let started = Instant::now();
    let loaded: Vec<Loaded<FeedPost>> = rooms
        .iter()
        .map(|(id, room)| {
            loaded_of(room, |item| FeedPost {
                room_id: id.to_string(),
                kind: room.kind,
                ts: item.as_event().map_or(0, |e| e.timestamp().0.into()),
                item: item.clone(),
            })
        })
        .collect();
    let merged = merge(loaded);
    let snapshot = FeedSnapshot {
        version: *version + 1,
        posts: Arc::new(merged.shown),
        ready: true,
        has_more: merged.has_more,
        loading: rooms.values().any(|r| r.paginating),
        rooms: rooms.len(),
        invites: client
            .invited_rooms()
            .into_iter()
            .filter(super::is_social)
            .map(|room| room.room_id().to_string())
            .collect(),
    };
    let shown = snapshot.posts.len();
    let changed = FEED.borrow().posts != snapshot.posts
        || FEED.borrow().has_more != snapshot.has_more
        || FEED.borrow().loading != snapshot.loading
        || FEED.borrow().rooms != snapshot.rooms
        || FEED.borrow().invites != snapshot.invites
        || first;
    if changed {
        *version += 1;
        FEED.send_replace(snapshot);
        tracing::trace!(target: PERF, us = started.elapsed().as_micros() as u64, posts = shown, "feed: merged");
    }
    shown
}

/// A room's posts (via `post`) and how far back it is loaded.
fn loaded_of<T>(room: &RoomFeed, post: impl Fn(&Arc<TimelineItem>) -> T) -> Loaded<T> {
    let mut oldest = None::<u64>;
    let mut posts = Vec::new();
    for item in &room.items {
        let Some(event) = item.as_event() else {
            continue;
        };
        let ts: u64 = event.timestamp().0.into();
        oldest = Some(oldest.map_or(ts, |o| o.min(ts)));
        if super::post::is_post(event) {
            posts.push((ts, post(item)));
        }
    }
    Loaded {
        posts,
        oldest,
        at_start: room.at_start,
    }
}

/// One room's loaded posts `(timestamp, post)`, the timestamp of its oldest
/// loaded event, and whether its history is fully loaded.
pub(crate) struct Loaded<T> {
    pub posts: Vec<(u64, T)>,
    pub oldest: Option<u64>,
    pub at_start: bool,
}

pub(crate) struct Merged<T> {
    /// Newest first, down to the watermark.
    pub shown: Vec<T>,
    /// Indices of the rooms holding the watermark (to page back).
    pub limiting: Vec<usize>,
    pub has_more: bool,
}

/// Merges rooms' posts by time, without holes: a post shows only if no room
/// with older history unloaded could have one newer than it. A room with
/// nothing loaded yet holds everything back.
pub(crate) fn merge<T>(rooms: Vec<Loaded<T>>) -> Merged<T> {
    let pending = |r: &Loaded<T>| !r.at_start;
    let watermark = rooms
        .iter()
        .filter(|r| pending(r))
        .map(|r| r.oldest.unwrap_or(u64::MAX))
        .max();
    let limiting = rooms
        .iter()
        .enumerate()
        .filter(|(_, r)| pending(r) && Some(r.oldest.unwrap_or(u64::MAX)) == watermark)
        .map(|(i, _)| i)
        .collect();
    let has_more = watermark.is_some();
    let mut shown: Vec<(u64, T)> = rooms
        .into_iter()
        .flat_map(|r| r.posts)
        .filter(|(ts, _)| watermark.is_none_or(|w| *ts >= w))
        .collect();
    shown.sort_by_key(|(ts, _)| std::cmp::Reverse(*ts));
    Merged {
        shown: shown.into_iter().map(|(_, post)| post).collect(),
        limiting,
        has_more,
    }
}
