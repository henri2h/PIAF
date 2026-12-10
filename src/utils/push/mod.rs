use std::path::Path;

#[cfg(target_os = "android")]
mod android;
mod payload;
#[cfg(target_os = "android")]
pub mod sync_notify;

#[cfg(target_os = "android")]
pub use android::{
    ANDROID_APP_CONTEXT, APP_CLASS_LOADER, JAVA_VM, cancel_read_notifications_after_sync,
    register_accounts_push,
};
#[cfg(target_os = "android")]
pub(crate) use android::{find_app_class, with_app_class};
pub use payload::{
    NotifOutcome, NotifPayload, fetch_event_image, fetch_notification_payload, get_read_rooms,
};

use crate::utils::matrix::room_of;
use matrix_sdk::{
    Client,
    ruma::{
        EventId,
        api::client::push::{PusherIds, PusherInit, PusherKind},
        push::{HttpPusherData, PushFormat},
    },
};
use tokio::fs;

const APP_ID: &str = "app.piaf.android";
const ENDPOINT_FILENAME: &str = "push_endpoint";
const GATEWAY_FILENAME: &str = "push_gateway";
const REGISTERED_FILENAME: &str = "push_registered";
const DEFAULT_GATEWAY: &str = "https://matrix.gateway.unifiedpush.org/_matrix/push/v1/notify";

fn endpoint_file(dir: &Path) -> std::path::PathBuf {
    dir.join(ENDPOINT_FILENAME)
}

fn gateway_file(dir: &Path) -> std::path::PathBuf {
    dir.join(GATEWAY_FILENAME)
}

/// The gateway saved in an account's directory (`PushReceiver` resolves it
/// from the endpoint), else the default one.
async fn resolve_gateway(dir: &Path) -> String {
    match fs::read_to_string(gateway_file(dir)).await {
        Ok(gw) => {
            let gw = gw.trim().to_string();
            if gw.is_empty() {
                DEFAULT_GATEWAY.to_string()
            } else {
                gw
            }
        }
        Err(_) => DEFAULT_GATEWAY.to_string(),
    }
}

pub async fn get_push_gateway() -> String {
    match account_dir() {
        Some(dir) => resolve_gateway(&dir).await,
        None => DEFAULT_GATEWAY.to_string(),
    }
}

pub async fn set_push_gateway(gateway: &str) {
    let Some(dir) = account_dir() else { return };
    if gateway.trim().is_empty() {
        let _ = fs::remove_file(gateway_file(&dir)).await;
    } else {
        let _ = fs::write(gateway_file(&dir), gateway.trim()).await;
    }
}

/// Read the persisted UP endpoint (if any) and register it with the homeserver.
pub async fn register_pusher_if_stored(client: &Client, dir: &Path) {
    let file = endpoint_file(dir);
    // No file: no endpoint stored yet, nothing to do.
    if let Ok(endpoint) = fs::read_to_string(&file).await {
        let endpoint = endpoint.trim().to_string();
        if !endpoint.is_empty() {
            // Never log the endpoint: anyone holding it can push to this device.
            tracing::info!("Registering persisted UP pusher");
            register_pusher(client, dir, &endpoint).await;
        }
    }
}

/// The last registration sent for an account (`dir`): when (ms) and what.
fn registered_file(dir: &Path) -> std::path::PathBuf {
    dir.join(REGISTERED_FILENAME)
}

/// A registration this old is sent again: the server may have dropped it.
const REGISTRATION_TTL_MS: u64 = 24 * 60 * 60 * 1000;

/// One registration at a time: a start asks from several places (the
/// distributor's endpoint, the stored one), each a `set_pusher` + `get_pushers`
/// round trip competing with the first sync.
static REGISTERING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn registration(gateway: &str, endpoint: &str) -> String {
    format!("{gateway}\n{endpoint}")
}

/// Whether this endpoint, with the account's gateway, was registered in the
/// last [`REGISTRATION_TTL_MS`]. An account directory holds one session (a
/// sign-in makes a new one), so one device.
pub async fn is_registered(dir: &Path, endpoint: &str) -> bool {
    let Ok(saved) = fs::read_to_string(registered_file(dir)).await else {
        return false;
    };
    let Some((at, saved)) = saved.split_once('\n') else {
        return false;
    };
    let fresh = at
        .parse::<u64>()
        .is_ok_and(|at| crate::utils::now_ms().saturating_sub(at) < REGISTRATION_TTL_MS);
    fresh && saved == registration(&resolve_gateway(dir).await, endpoint)
}

/// Register (or update) an HTTP pusher for the given UP endpoint URL, unless
/// it was registered lately ([`is_registered`]). `dir`: the account's
/// directory (its gateway).
pub async fn register_pusher(client: &Client, dir: &Path, endpoint: &str) {
    let _one = REGISTERING.lock().await;
    if is_registered(dir, endpoint).await {
        tracing::info!("UP pusher already registered");
        return;
    }
    send_pusher(client, dir, endpoint).await;
}

/// Sends the pusher for `endpoint`, even if it was registered lately.
///
/// The pushkey is the UP endpoint URL itself so the push gateway can route
/// the notification back to the correct UP subscriber. Each account has its
/// own UnifiedPush instance, so its own endpoint.
async fn send_pusher(client: &Client, dir: &Path, endpoint: &str) {
    let gw = resolve_gateway(dir).await;
    tracing::info!("Registering UP pusher: gateway={gw}");
    let sent = registration(&gw, endpoint);

    let mut http_data = HttpPusherData::new(gw);
    http_data.format = Some(PushFormat::EventIdOnly);

    let pusher = PusherInit {
        ids: PusherIds::new(endpoint.to_string(), APP_ID.to_string()),
        kind: PusherKind::Http(http_data),
        app_display_name: "PIAF".to_string(),
        device_display_name: client
            .device_id()
            .map(|d| d.to_string())
            .unwrap_or_else(|| "Android".to_string()),
        lang: "en".to_string(),
        // Store device_id in profile_tag so we can correlate with device list.
        profile_tag: client.device_id().map(|d| d.to_string()),
    };

    // `append: false` (the spec default): replaces a pusher with the same push key.
    match client.pusher().set(pusher.into(), false).await {
        Ok(_) => tracing::info!("UP pusher registered successfully"),
        Err(e) => {
            tracing::warn!("failed to register UP pusher: {e}");
            return;
        }
    }
    let record = format!("{}\n{sent}", crate::utils::now_ms());
    let _ = fs::write(registered_file(dir), record).await;
    delete_stale_pushers(client, endpoint).await;
}

/// Deletes this device's other pushers: an endpoint replaced by a new one,
/// or the single instance shared by all accounts before.
async fn delete_stale_pushers(client: &Client, endpoint: &str) {
    use matrix_sdk::ruma::api::client::push::get_pushers;
    let Some(device_id) = client.device_id().map(|d| d.to_string()) else {
        return;
    };
    let Ok(response) = client.send(get_pushers::v3::Request::new()).await else {
        return;
    };
    for pusher in response.pushers {
        let ours = pusher.ids.app_id == APP_ID
            && pusher.profile_tag.as_deref() == Some(device_id.as_str())
            && pusher.ids.pushkey != endpoint;
        if ours && let Err(e) = client.pusher().delete(pusher.ids).await {
            tracing::warn!("failed to delete a stale UP pusher: {e}");
        }
    }
}

/// Unregister the HTTP pusher and delete the endpoint file.
pub async fn unregister_pusher(client: &Client, dir: &Path) {
    let endpoint = match fs::read_to_string(endpoint_file(dir)).await {
        Ok(s) => s.trim().to_string(),
        Err(_) => return,
    };
    if endpoint.is_empty() {
        return;
    }

    let ids = PusherIds::new(endpoint, APP_ID.to_string());
    if let Err(e) = client.pusher().delete(ids).await {
        tracing::warn!("failed to delete UP pusher: {e}");
    }

    let _ = fs::remove_file(endpoint_file(dir)).await;
    let _ = fs::remove_file(registered_file(dir)).await;
}

/// Persist the endpoint URL to disk so it survives app restarts.
pub async fn persist_endpoint(dir: &Path, endpoint: &str) {
    let _ = fs::write(endpoint_file(dir), endpoint).await;
}

/// Delete the persisted endpoint file.
pub async fn clear_endpoint(dir: &Path) {
    let _ = fs::remove_file(endpoint_file(dir)).await;
    let _ = fs::remove_file(registered_file(dir)).await;
}

/// The active account's directory: its endpoint and gateway.
fn account_dir() -> Option<std::path::PathBuf> {
    crate::utils::matrix::account_dir().map(Path::to_path_buf)
}

/// Read the currently stored UP endpoint URL, if any.
pub async fn get_current_endpoint() -> Option<String> {
    let dir = account_dir()?;
    fs::read_to_string(endpoint_file(&dir))
        .await
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Check whether a pusher for this app is currently registered on the homeserver.
pub async fn is_pusher_registered(client: &Client) -> bool {
    use matrix_sdk::ruma::api::client::push::get_pushers;
    client
        .send(get_pushers::v3::Request::new())
        .await
        .map(|r| r.pushers.iter().any(|p| p.ids.app_id == APP_ID))
        .unwrap_or(false)
}

/// Re-register using the stored endpoint (convenience for UI actions).
/// Returns `Ok(endpoint_url)` on success, `Err(message)` on failure.
pub async fn reregister(client: &Client) -> Result<String, String> {
    let Some(dir) = account_dir() else {
        return Err("Data directory not available".into());
    };
    let Some(endpoint) = fs::read_to_string(endpoint_file(&dir))
        .await
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    else {
        return Err("No UP endpoint stored — open the app after installing a distributor".into());
    };
    let _one = REGISTERING.lock().await;
    send_pusher(client, &dir, &endpoint).await;
    Ok(endpoint)
}

/// Unregister using the globally known base dir (convenience for UI actions).
pub async fn unregister(client: &Client) -> Result<(), String> {
    let Some(dir) = account_dir() else {
        return Err("Data directory not available".into());
    };
    unregister_pusher(client, &dir).await;
    Ok(())
}

/// Sends a plain text message (a notification's quick reply).
pub async fn send_text(client: &Client, room_id: &str, body: &str) -> bool {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;

    let Some(room) = room_of(client, room_id) else {
        return false;
    };
    match room.send(RoomMessageEventContent::text_plain(body)).await {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!("notification reply failed: {e}");
            false
        }
    }
}

/// Marks the room read up to `event_id` (a notification's "Mark as read").
pub async fn mark_read(client: &Client, room_id: &str, event_id: &str) -> bool {
    use matrix_sdk::room::Receipts;

    let (Some(room), Ok(event_id)) = (room_of(client, room_id), EventId::parse(event_id)) else {
        return false;
    };
    let receipts = Receipts::new().fully_read_marker(event_id.clone());
    let receipts = if crate::utils::prefs::SEND_READ_RECEIPTS.get() {
        receipts.public_read_receipt(event_id)
    } else {
        receipts.private_read_receipt(event_id)
    };
    let sent = room.send_multiple_receipts(receipts).await;
    let _ = room.set_unread_flag(false).await;
    if let Err(e) = &sent {
        tracing::warn!("notification mark as read failed: {e}");
    }
    sent.is_ok()
}

pub struct PusherInfo {
    pub device_name: String,
    pub pushkey: String,
    pub app_id: String,
    /// Milliseconds since Unix epoch of the last known activity for this session.
    pub last_seen_ts: Option<u64>,
}

/// List all pushers registered with the homeserver, sorted by last-seen date (newest first).
pub async fn get_registered_pushers(client: &Client) -> Vec<PusherInfo> {
    use matrix_sdk::ruma::api::client::{device::get_devices, push::get_pushers};

    let pushers = client
        .send(get_pushers::v3::Request::new())
        .await
        .map(|r| r.pushers)
        .unwrap_or_default();

    let devices = client
        .send(get_devices::v3::Request::new())
        .await
        .map(|r| r.devices)
        .unwrap_or_default();

    // Map device_id -> last_seen_ts
    let device_ts: std::collections::HashMap<String, u64> = devices
        .into_iter()
        .filter_map(|d| {
            let ts = u64::from(d.last_seen_ts?.get());
            Some((d.device_id.to_string(), ts))
        })
        .collect();

    let mut infos: Vec<PusherInfo> = pushers
        .into_iter()
        .map(|p| {
            // profile_tag holds the device_id when set by the current PIAF version.
            let last_seen_ts = p
                .profile_tag
                .as_deref()
                .and_then(|tag| device_ts.get(tag).copied());
            PusherInfo {
                device_name: p.device_display_name,
                pushkey: p.ids.pushkey,
                app_id: p.ids.app_id,
                last_seen_ts,
            }
        })
        .collect();

    // Most-recently-active first; pushers without a timestamp go last.
    infos.sort_by_key(|info| std::cmp::Reverse(info.last_seen_ts));
    infos
}
