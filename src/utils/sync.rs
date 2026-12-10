//! Background sync through matrix-sdk-ui's `SyncService`: one sliding-sync
//! connection for the room list (account data, receipts, typing) plus the
//! encryption sync (to-device, e2ee). Replaces the classic `/sync` loop.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk_ui::RoomListService;
use matrix_sdk_ui::sync_service::{State, SyncService};
use tokio::sync::broadcast::error::RecvError;

use crate::utils::room_list::{refresh, refresh_room, resolve_invite_dm_flags};

static SYNC_SERVICE: OnceLock<Arc<SyncService>> = OnceLock::new();

/// Events per room in room list updates. Kept at 1: on large accounts every
/// extra event is multiplied by thousands of rooms. Rows without a usable
/// preview get one through a room subscription (20 events, see
/// `RoomListItem`'s preview fetch) plus `track_latest_event`.
const ROOM_LIST_TIMELINE_LIMIT: u32 = 1;

/// Delay before restarting after a sync error (not network loss: offline mode handles that).
const RESTART_DELAY: Duration = Duration::from_secs(5);

/// Builds the sync service once per process. Doesn't start it.
pub async fn init(client: &Client) -> anyhow::Result<()> {
    if SYNC_SERVICE.get().is_some() {
        return Ok(());
    }
    let service = SyncService::builder(client.clone())
        .with_offline_mode()
        // Persist the sliding-sync position: without it every launch re-downloads
        // the whole room list, 100 rooms per batch.
        .with_share_pos(true)
        .with_room_list_timeline_limit(ROOM_LIST_TIMELINE_LIMIT)
        .build()
        .await?;
    let _ = SYNC_SERVICE.set(Arc::new(service));
    Ok(())
}

pub fn room_list_service() -> Option<Arc<RoomListService>> {
    SYNC_SERVICE.get().map(|s| s.room_list_service())
}

/// Rooms with a sliding-sync subscription: the ones on screen (counted, a
/// room can be open twice: list + panel) and the latest preview fetch.
/// Without one, an open room only gets the room list's single event per
/// update: two messages between syncs make the response `limited`, and the
/// event cache then unloads everything but the newest messages.
#[derive(Default)]
struct Subscriptions {
    open: HashMap<OwnedRoomId, usize>,
    previews: Vec<OwnedRoomId>,
}

impl Subscriptions {
    /// Every subscribed room, once.
    fn rooms(&self) -> Vec<OwnedRoomId> {
        let mut ids: Vec<OwnedRoomId> = self.open.keys().cloned().collect();
        ids.extend(
            self.previews
                .iter()
                .filter(|id| !self.open.contains_key(*id))
                .cloned(),
        );
        ids
    }
}

static SUBSCRIPTIONS: LazyLock<Mutex<Subscriptions>> = LazyLock::new(Default::default);

/// Keeps the room subscribed while alive.
pub struct RoomSubscription(OwnedRoomId);

impl Drop for RoomSubscription {
    fn drop(&mut self) {
        let mut subs = SUBSCRIPTIONS.lock().unwrap();
        if let Some(count) = subs.open.get_mut(&self.0) {
            *count -= 1;
            if *count == 0 {
                subs.open.remove(&self.0);
            }
        }
        drop(subs);
        apply_subscriptions();
    }
}

/// Subscribes to `room_id` (20 events per update) until the guard is dropped.
pub fn subscribe_room(room_id: &str) -> Option<RoomSubscription> {
    let room_id = OwnedRoomId::try_from(room_id).ok()?;
    *SUBSCRIPTIONS
        .lock()
        .unwrap()
        .open
        .entry(room_id.clone())
        .or_default() += 1;
    apply_subscriptions();
    Some(RoomSubscription(room_id))
}

/// Preview subscriptions kept: about a screen of rows.
const MAX_PREVIEWS: usize = 20;

/// Subscribes to `room_ids` for their previews, on top of the latest
/// [`MAX_PREVIEWS`] ones: each row asks for its own room, so replacing the
/// set would only keep the last row's.
pub fn subscribe_previews(room_ids: Vec<OwnedRoomId>) {
    let changed = add_previews(&mut SUBSCRIPTIONS.lock().unwrap().previews, room_ids);
    if changed {
        apply_subscriptions();
    }
}

/// Appends the new ids, dropping the oldest past [`MAX_PREVIEWS`].
fn add_previews(previews: &mut Vec<OwnedRoomId>, room_ids: Vec<OwnedRoomId>) -> bool {
    let before = previews.len();
    for id in room_ids {
        if !previews.contains(&id) {
            previews.push(id);
        }
    }
    let added = previews.len() != before;
    let excess = previews.len().saturating_sub(MAX_PREVIEWS);
    previews.drain(..excess);
    added
}

fn apply_subscriptions() {
    // Applied one at a time, each reading the set when its turn comes: the
    // last one sent is the latest set.
    static APPLYING: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(Default::default);
    // A guard dropped while the app shuts down has no runtime left.
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    runtime.spawn(async {
        let _turn = APPLYING.lock().await;
        let Some(service) = room_list_service() else {
            return;
        };
        let room_ids = SUBSCRIPTIONS.lock().unwrap().rooms();
        let refs: Vec<&matrix_sdk::ruma::RoomId> = room_ids.iter().map(|id| id.as_ref()).collect();
        service.set_room_subscriptions(&refs).await;
    });
}

/// Starts syncing and the watchers that feed the UI. Call once.
pub fn start(client: Client) {
    // The background connection and the activity can both get here in one
    // process: the first one starts it.
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let Some(service) = SYNC_SERVICE.get().cloned() else {
        tracing::error!("sync: start called before init");
        return;
    };
    tokio::spawn(watch_state(service.clone()));
    tokio::spawn(after_first_response(service.room_list_service()));
    tokio::spawn(crate::utils::device_name::rename_legacy(client.clone()));
    tokio::spawn(watch_room_info(client.clone()));
    crate::utils::spaces::start(client.clone());
    crate::utils::verification::listen();
    // Mutes are push rules: global, not in any room's update.
    client.add_event_handler(
        |_: matrix_sdk::ruma::events::push_rules::PushRulesEvent| async { refresh("push_rules") },
    );
    tokio::spawn(watch_room_updates(client));
    tokio::spawn(async move { service.start().await });
    crate::utils::history_prefetch::start();
}

pub async fn stop() {
    if let Some(service) = SYNC_SERVICE.get() {
        service.stop().await;
    }
}

/// Once the server answered the first time (the room list leaves `Init` only
/// after a processed response; `sync_service::State::Running` comes as soon as
/// the service starts): registers for push, off the startup path (its requests
/// and the distributor's answer, handled on the main thread, competed with the
/// first sync and the first frame).
async fn after_first_response(rooms: Arc<RoomListService>) {
    use matrix_sdk_ui::room_list_service::State as Rooms;
    let answered =
        |state: &Rooms| matches!(state, Rooms::SettingUp | Rooms::Recovering | Rooms::Running);
    let mut states = rooms.state();
    // `next` only yields changes: the first answer may already be in.
    let mut state = Some(states.get());
    while let Some(current) = state {
        if answered(&current) {
            crate::logging::boot("first sync response");
            #[cfg(target_os = "android")]
            register_pusher().await;
            return;
        }
        state = states.next().await;
    }
}

/// Mirrors the service state into the connection flags; restarts after errors.
async fn watch_state(service: Arc<SyncService>) {
    let mut states = service.state();
    while let Some(state) = states.next().await {
        tracing::debug!("sync state: {state:?}");
        match state {
            State::Running => {
                crate::DISCONNECTED.store(false, Ordering::Relaxed);
            }
            State::Offline => crate::DISCONNECTED.store(true, Ordering::Relaxed),
            State::Error(e) => {
                if crate::SESSION_EXPIRED.load(Ordering::Relaxed) {
                    break;
                }
                tracing::warn!("sync error, restarting in {RESTART_DELAY:?}: {e}");
                crate::DISCONNECTED.store(true, Ordering::Relaxed);
                let service = service.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(RESTART_DELAY).await;
                    if !crate::SESSION_EXPIRED.load(Ordering::Relaxed) {
                        service.start().await;
                    }
                });
            }
            State::Idle | State::Terminated => {}
        }
        let _ = crate::SYNC_TX.get().expect("not initialized").send(());
    }
}

static TRACKED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

/// Whether the room's row asked for its latest event (see `track_latest_event`).
pub fn is_tracked(room_id: &str) -> bool {
    TRACKED.lock().unwrap().contains(room_id)
}

/// Latest events are computed lazily, only for registered rooms; without this
/// a room's preview stays empty until a timeline for it is opened. Called by
/// room rows as they're shown, so large accounts only pay for visible rooms.
/// New values arrive as `LATEST_EVENT` notable updates (see `watch_room_info`).
pub fn track_latest_event(room_id: &str) {
    if !TRACKED.lock().unwrap().insert(room_id.to_string()) {
        return;
    }
    // The summary now carries the preview and avatar heroes.
    crate::utils::room_list::refresh_room("track", room_id);
    let Ok(room_id) = OwnedRoomId::try_from(room_id) else {
        return;
    };
    let Some(client) = crate::utils::matrix::CLIENT.get().cloned() else {
        return;
    };
    tokio::spawn(async move {
        if let Err(e) = client.latest_events().await.listen_to_room(&room_id).await {
            tracing::warn!("latest events: can't listen to {room_id}: {e}");
        }
    });
}

/// Wakes the UI after each processed sync response that changed the room list.
async fn watch_room_updates(client: Client) {
    let mut updates = client.subscribe_to_all_room_updates();
    // Invites restored from the store, before any sync update.
    resolve_invite_dm_flags(&client).await;
    while let update @ (Ok(_) | Err(RecvError::Lagged(_))) = updates.recv().await {
        resolve_invite_dm_flags(&client).await;
        // Only the rooms in the update can have changed (their room info
        // updates come too, `m.direct` included); a missed one, all.
        match update {
            Ok(update) => {
                for room_id in update.iter_all_room_ids() {
                    refresh_room("sync", room_id.as_str());
                }
            }
            Err(_) => refresh("sync"),
        }
        #[cfg(target_os = "android")]
        {
            let client = client.clone();
            tokio::spawn(async move {
                crate::utils::push::cancel_read_notifications_after_sync(&client).await;
            });
        }
    }
}

/// Room info changes that don't come with a room update (unread marker, receipts,
/// latest event, names). One per room; `refresh` coalesces them.
async fn watch_room_info(client: Client) {
    let mut updates = client.room_info_notable_update_receiver();
    loop {
        match updates.recv().await {
            Ok(update) if !affects_list(update.reasons.bits()) => {}
            Ok(update) => refresh_room("room_info", update.room_id.as_str()),
            Err(RecvError::Lagged(_)) => refresh("room_info"),
            Err(RecvError::Closed) => break,
        }
    }
}

/// `RoomInfoNotableUpdateReasons::ACTIVE_SERVICE_MEMBERS` (the type isn't re-exported).
const SERVICE_MEMBERS_BIT: u16 = 0b0100_0000;

/// Whether a room info change (reason bits) can alter a visible list field.
/// Service members only matter to calls and bridges, not to the list.
fn affects_list(reasons: u16) -> bool {
    reasons & !SERVICE_MEMBERS_BIT != 0
}

#[cfg(target_os = "android")]
async fn register_pusher() {
    crate::utils::push::register_accounts_push();
    let dir = crate::utils::matrix::account_dir();
    if let (Some(dir), Some(client)) = (dir, crate::utils::matrix::CLIENT.get()) {
        crate::utils::push::register_pusher_if_stored(client, dir).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscriptions_cover_open_rooms_and_previews_once() {
        let (a, b) = (
            OwnedRoomId::try_from("!a:x").unwrap(),
            OwnedRoomId::try_from("!b:x").unwrap(),
        );
        let subs = Subscriptions {
            open: HashMap::from([(a.clone(), 2)]),
            previews: vec![a.clone(), b.clone()],
        };
        let mut rooms = subs.rooms();
        rooms.sort();
        assert_eq!(rooms, [a, b]);
    }

    #[test]
    fn service_member_updates_do_not_touch_the_list() {
        assert!(!affects_list(SERVICE_MEMBERS_BIT));
        assert!(affects_list(SERVICE_MEMBERS_BIT | 0b10));
        assert!(affects_list(0b1000_0000));
    }

    #[test]
    fn previews_add_up_and_keep_the_latest() {
        let id = |i: usize| OwnedRoomId::try_from(format!("!{i}:x")).unwrap();
        let mut previews = Vec::new();
        for i in 0..MAX_PREVIEWS + 5 {
            assert!(add_previews(&mut previews, vec![id(i)]));
        }
        assert!(!add_previews(&mut previews, vec![id(MAX_PREVIEWS + 4)]));
        assert_eq!(previews.len(), MAX_PREVIEWS);
        assert_eq!(previews[0], id(5));
    }
}
