//! Keeps the event cache ahead of the rooms the user is about to open.
//!
//! The room list syncs one event per room: a room that got several messages
//! while the app was closed or in the background comes back from the sync
//! with only its newest message after a gap, and opening it waits for
//! `/messages`. Two ways fill it before the user opens the room:
//! - [`start`], in the app: after each sync, the unread rooms (then the top
//!   of the list, once) load their first page in the background.
//! - [`catch_up`], from a push: a one-off sliding sync of the pushed room
//!   stores its newest events, so the room opens from the store even when
//!   the app was killed. The app's own sync then finds them known: no gap.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::sync::sync_events::v5::request::RoomSubscription;
use matrix_sdk::ruma::{OwnedRoomId, RoomId, UInt};

use crate::logging::PERF;
use crate::utils::room_list;

/// Rooms warmed once at startup, in list order (unread rooms are warmed
/// whatever their place).
const TOP_ROOMS: usize = 10;
/// Events a room should hold in memory: what the room page's first page asks
/// for.
const EVENTS: usize = 40;
/// Lets a burst of sync updates settle before looking at the list.
const SETTLE: Duration = Duration::from_millis(500);
/// A room that doesn't answer doesn't hold up the next ones.
const ROOM_TIMEOUT: Duration = Duration::from_secs(15);

/// Starts the prefetch once the room list is built. Call once per process.
pub fn start() {
    tokio::spawn(async {
        let mut list = room_list::receiver().clone();
        if list
            .wait_for(|snapshot| snapshot.version > 0)
            .await
            .is_err()
        {
            return;
        }
        // The newest message each room was warmed at: a room is looked at
        // again only once it got a new one.
        let mut warmed: HashMap<OwnedRoomId, Option<u64>> = HashMap::new();
        let mut first = true;
        loop {
            if !crate::DISCONNECTED.load(Ordering::Relaxed) {
                let rooms: Vec<_> = list
                    .borrow_and_update()
                    .rooms
                    .iter()
                    .enumerate()
                    .filter(|(idx, summary)| {
                        !summary.is_invite
                            && (is_unread(summary) || (first && *idx < TOP_ROOMS))
                            && warmed.get(summary.room.room_id()) != Some(&summary.latest_ts)
                    })
                    .map(|(_, summary)| (summary.room.clone(), summary.latest_ts))
                    .collect();
                first = false;
                let started = std::time::Instant::now();
                let count = rooms.len();
                // One at a time: a burst would compete with the sync and the
                // room the user opens meanwhile.
                for (room, latest_ts) in rooms {
                    warm(&room).await;
                    warmed.insert(room.room_id().to_owned(), latest_ts);
                }
                if count > 0 {
                    tracing::debug!(target: PERF, ms = started.elapsed().as_millis() as u64, rooms = count, "history prefetch");
                }
            }
            if list.changed().await.is_err() {
                return;
            }
            tokio::time::sleep(SETTLE).await;
        }
    });
}

fn is_unread(summary: &room_list::RoomSummary) -> bool {
    summary.unread_messages > 0 || summary.notifications > 0 || summary.marked_unread
}

/// Loads `room`'s history up to [`EVENTS`] in memory: from the store, or
/// from the server across a gap a limited sync left. Nothing when it already
/// holds them.
async fn warm(room: &matrix_sdk::Room) {
    let Ok((cache, _guard)) = room.event_cache().await else {
        return;
    };
    let held = cache.events().await.map(|events| events.len()).unwrap_or(0);
    if held >= EVENTS {
        return;
    }
    let missing = u16::try_from(EVENTS - held).unwrap_or(u16::MAX);
    let _ = tokio::time::timeout(
        ROOM_TIMEOUT,
        cache.pagination().run_backwards_until(missing),
    )
    .await;
}

/// Events stored by a push's catch-up: about a screen.
const CATCH_UP_EVENTS: u32 = 20;
/// The catch-up runs after the notification is shown, on the push thread.
const CATCH_UP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the event cache may take to store what the sync returned.
const STORE_TIMEOUT: Duration = Duration::from_secs(3);

/// Stores the newest events of `room_id` (a push just announced one), through
/// a one-off sliding sync of that room alone: its own connection, no
/// extensions (to-device messages stay the app sync's).
pub async fn catch_up(client: &Client, room_id: &str) {
    let Ok(room_id) = RoomId::parse(room_id) else {
        return;
    };
    let started = std::time::Instant::now();
    let result = tokio::time::timeout(CATCH_UP_TIMEOUT, catch_up_room(client, &room_id)).await;
    let ok = matches!(result, Ok(Ok(())));
    if let Ok(Err(e)) = &result {
        tracing::debug!("push catch-up failed: {e:#}");
    }
    tracing::debug!(target: PERF, ms = started.elapsed().as_millis() as u64, ok, "push catch-up");
}

async fn catch_up_room(client: &Client, room_id: &RoomId) -> anyhow::Result<()> {
    use futures::StreamExt;

    // A process started for a push has no sync: the event cache only stores
    // sync responses once subscribed.
    let event_cache = client.event_cache();
    event_cache.subscribe()?;
    let mut stored = event_cache.subscribe_to_room_generic_updates();

    let sync = client.sliding_sync("piaf-catchup")?.build().await?;
    let mut settings = RoomSubscription::default();
    settings.timeline_limit = UInt::from(CATCH_UP_EVENTS);
    sync.add_room_subscriptions(&[room_id], Some(settings), false);
    {
        let stream = sync.sync();
        futures::pin_mut!(stream);
        stream
            .next()
            .await
            .ok_or_else(|| anyhow::anyhow!("sync stream ended"))??;
    }
    // The event cache stores the response from its own task.
    let _ = tokio::time::timeout(STORE_TIMEOUT, async {
        while let Ok(update) = stored.recv().await {
            if update.room_id == room_id {
                break;
            }
        }
    })
    .await;
    Ok(())
}
