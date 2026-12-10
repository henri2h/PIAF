//! Android without a push distributor: the background connection
//! (`BackgroundSyncService.kt`, a foreground service) keeps the sync running,
//! and its new messages and invites become the notifications a push would
//! have shown, through the same Kotlin path (`RoomNotifications.show`).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use matrix_sdk::event_handler::RawEvent;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::room::member::{MembershipState, StrippedRoomMemberEvent};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::{Client, Room};

use super::android::notify_from_sync;

/// Set while the background connection runs (no push distributor).
pub static BACKGROUND_SYNC: AtomicBool = AtomicBool::new(false);

/// Older events are catch-up after a restart, not news.
const MAX_AGE_MS: u64 = 5 * 60 * 1000;
/// When the handlers were registered: earlier events never notify.
static SINCE_MS: AtomicU64 = AtomicU64::new(0);

/// The event id standing for an invite (stripped state has none): unique per
/// room, so the notification is shown once.
pub const INVITE_EVENT_PREFIX: &str = "$piaf-invite-";

/// Registers the handlers once per process. They act only while
/// [`BACKGROUND_SYNC`] is set and the app isn't on screen.
pub fn register(client: &Client) {
    static ONCE: OnceLock<()> = OnceLock::new();
    if ONCE.set(()).is_err() {
        return;
    }
    SINCE_MS.store(crate::utils::now_ms(), Ordering::Relaxed);
    client.add_event_handler(
        |ev: AnySyncTimelineEvent, room: Room, client: Client, raw: RawEvent| async move {
            on_timeline_event(ev, room, client, raw).await;
        },
    );
    client.add_event_handler(
        |ev: StrippedRoomMemberEvent, room: Room, client: Client| async move {
            on_invite(ev, room, client);
        },
    );
}

fn active() -> bool {
    BACKGROUND_SYNC.load(Ordering::Relaxed) && !crate::APP_FOCUSED.load(Ordering::Relaxed)
}

async fn on_timeline_event(ev: AnySyncTimelineEvent, room: Room, client: Client, raw: RawEvent) {
    if !active() || !matches!(ev, AnySyncTimelineEvent::MessageLike(_)) {
        return;
    }
    if client.user_id() == Some(ev.sender()) {
        return;
    }
    let ts: u64 = ev.origin_server_ts().0.into();
    let now = crate::utils::now_ms();
    if ts < SINCE_MS.load(Ordering::Relaxed) || now.saturating_sub(ts) > MAX_AGE_MS {
        return;
    }
    // The account's push rules decide, as the push gateway would.
    let raw: Raw<AnySyncTimelineEvent> = Raw::from_json(raw.0);
    let notify = match room.event_push_actions(&raw).await {
        Ok(Some(actions)) => actions.iter().any(|action| action.should_notify()),
        Ok(None) => false,
        Err(_) => true,
    };
    if notify {
        show(room.room_id().as_str(), ev.event_id().as_str());
    }
}

fn on_invite(ev: StrippedRoomMemberEvent, room: Room, client: Client) {
    if !active()
        || ev.content.membership != MembershipState::Invite
        || client.user_id() != Some(&*ev.state_key)
    {
        return;
    }
    let event_id = format!("{INVITE_EVENT_PREFIX}{}", room.room_id());
    show(room.room_id().as_str(), &event_id);
}

/// Hands the event to Kotlin, which shows it like a pushed one. JNI blocks:
/// off the async worker.
fn show(room_id: &str, event_id: &str) {
    let Some((account, _)) = crate::utils::matrix::ACCOUNT.get() else {
        return;
    };
    let (account, room_id, event_id) = (account.clone(), room_id.to_string(), event_id.to_string());
    tokio::task::spawn_blocking(move || notify_from_sync(&account, &room_id, &event_id));
}
