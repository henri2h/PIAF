//! Live cursors: where the others who have a note open are (cursor or
//! selection), shown in its editor.
//!
//! Ephemeral, so never room events: Olm-encrypted to-device messages
//! ([`ids::CURSOR`]), only between devices of the note's joined members.
//! Positions are Yjs sticky indices (`NoteDoc::sticky`): they follow
//! concurrent edits, and resolve once the text they point into arrives.
//!
//! Opening a note sends a `hello` to every device of its members; devices
//! that have it open answer with their cursor and become peers. Cursor moves
//! then go to peers only (throttled), with a heartbeat; a peer not heard for
//! [`TTL`] is gone, and closing the note says `left`.
//!
//! Content: `{ "room_id", "hello": bool, "anchor": base64, "head": base64 }`
//! (no anchor / head: here, no cursor yet), or `{ "room_id", "left": true }`.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use matrix_sdk::deserialized_responses::EncryptionInfo;
use matrix_sdk::encryption::identities::Device;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::events::{AnyToDeviceEvent, AnyToDeviceEventContent};
use matrix_sdk::ruma::exports::serde_json::{Value, json};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedDeviceId, OwnedRoomId, OwnedUserId, RoomId};
use matrix_sdk::{Client, Room, RoomMemberships, RoomState};
use matrix_sdk_crypto::CollectStrategy;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;
use tokio::time::Instant;

use super::{doc, ids, is_note};

/// Cursor moves are sent at most this often.
const THROTTLE: Duration = Duration::from_millis(150);
/// Our cursor again to peers, so they know we're still here.
const HEARTBEAT: Duration = Duration::from_secs(20);
/// A peer not heard for this long has gone (closed the app, offline).
const TTL: Duration = Duration::from_secs(50);
const SWEEP: Duration = Duration::from_secs(5);

/// Someone else's cursor in a note.
#[derive(Clone, Debug, PartialEq)]
pub struct Collaborator {
    pub user_id: String,
    pub device_id: String,
    /// Display name; "You" for my other devices.
    pub name: String,
    /// Sticky anchor and head (`NoteDoc::resolve`), equal for a plain
    /// cursor; `None` while they haven't placed one.
    pub cursor: Option<Cursor>,
    /// When it last moved (ms), to show the name tag for a while.
    pub moved_ms: u64,
}

/// A cursor or selection: encoded sticky indices (anchor, head).
pub type Cursor = (Vec<u8>, Vec<u8>);

type PeerKey = (OwnedUserId, OwnedDeviceId);

struct RoomPresence {
    cursors: HashMap<PeerKey, (Collaborator, Instant)>,
    changed: watch::Sender<u64>,
    /// The task of the editor that has the note open here.
    open: Option<UnboundedSender<Msg>>,
}

impl RoomPresence {
    fn new() -> Self {
        Self {
            cursors: HashMap::new(),
            changed: watch::Sender::new(0),
            open: None,
        }
    }

    fn bump(&self) {
        self.changed.send_modify(|v| *v += 1);
    }
}

static ROOMS: LazyLock<Mutex<HashMap<OwnedRoomId, RoomPresence>>> = LazyLock::new(Default::default);

fn with_room<T>(room_id: &RoomId, f: impl FnOnce(&mut RoomPresence) -> T) -> T {
    let mut rooms = ROOMS.lock().unwrap();
    f(rooms
        .entry(room_id.to_owned())
        .or_insert_with(RoomPresence::new))
}

/// Bumped when a cursor in `room_id` moved, came or went.
pub fn changes(room_id: &RoomId) -> watch::Receiver<u64> {
    with_room(room_id, |p| p.changed.subscribe())
}

/// The others' cursors in `room_id`.
pub fn cursors(room_id: &RoomId) -> Vec<Collaborator> {
    let mut list: Vec<Collaborator> = with_room(room_id, |p| {
        p.cursors.values().map(|(c, _)| c.clone()).collect()
    });
    list.sort_by(|a, b| (&a.user_id, &a.device_id).cmp(&(&b.user_id, &b.device_id)));
    list
}

enum Msg {
    /// Our cursor moved.
    Cursor(Option<Cursor>),
    /// A device has the note open; `hello`: it just opened it, answer.
    Heard(PeerKey, bool),
    Gone(PeerKey),
    Leave,
}

/// This device has a note open (editing or reading): tells the others, and
/// where its cursor is. Clones share it; dropping the last says we left.
#[derive(Clone)]
pub struct Presence {
    inner: Arc<Joined>,
}

impl PartialEq for Presence {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

struct Joined {
    tx: UnboundedSender<Msg>,
}

impl Presence {
    /// `None`: here, without a cursor (reading).
    pub fn set_cursor(&self, cursor: Option<Cursor>) {
        let _ = self.inner.tx.send(Msg::Cursor(cursor));
    }
}

impl Drop for Joined {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Leave);
    }
}

/// Starts telling the others we have `room` open (call on tokio).
pub fn join(room: Room) -> Presence {
    let (tx, rx) = unbounded_channel();
    with_room(room.room_id(), |p| p.open = Some(tx.clone()));
    tokio::spawn(run(room, tx.clone(), rx));
    Presence {
        inner: Arc::new(Joined { tx }),
    }
}

/// Receives the others' cursors (once per client).
pub fn listen(client: &Client) {
    client.add_event_handler(
        |raw: Raw<AnyToDeviceEvent>, info: Option<EncryptionInfo>, client: Client| async move {
            if raw.get_field::<String>("type").ok().flatten().as_deref() != Some(ids::CURSOR) {
                return;
            }
            // Only encrypted ones: the sender and device are then Olm's.
            let Some(info) = info else {
                tracing::debug!(target: "piaf::notes", "unencrypted cursor ignored");
                return;
            };
            let Some(device) = info.sender_device.clone() else {
                return;
            };
            let content: Value = raw
                .get_field("content")
                .ok()
                .flatten()
                .unwrap_or(Value::Null);
            receive(&client, info.sender, device, &content).await;
        },
    );
}

async fn receive(client: &Client, user: OwnedUserId, device: OwnedDeviceId, content: &Value) {
    if client.user_id() == Some(&user) && client.device_id() == Some(&device) {
        return;
    }
    let Some(room) = content["room_id"]
        .as_str()
        .and_then(|id| RoomId::parse(id).ok())
        .and_then(|id| client.get_room(&id))
    else {
        return;
    };
    if !is_note(&room) || room.state() != RoomState::Joined {
        return;
    }
    // A member of the note, not anyone who knows its id.
    let member = room.get_member_no_sync(&user).await.ok().flatten();
    let Some(member) = member.filter(|m| *m.membership() == MembershipState::Join) else {
        return;
    };
    let key: PeerKey = (user.clone(), device.clone());
    let room_id = room.room_id();
    if content["left"].as_bool() == Some(true) {
        with_room(room_id, |p| {
            if p.cursors.remove(&key).is_some() {
                p.bump();
            }
            if let Some(open) = &p.open {
                let _ = open.send(Msg::Gone(key));
            }
        });
        return;
    }
    let cursor = content["anchor"]
        .as_str()
        .and_then(doc::decode)
        .zip(content["head"].as_str().and_then(doc::decode));
    let hello = content["hello"].as_bool() == Some(true);
    let name = if client.user_id() == Some(&user) {
        "You".to_string()
    } else {
        member
            .display_name()
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| user.localpart().to_string())
    };
    with_room(room_id, |p| {
        let moved_ms = match p.cursors.get(&key) {
            Some((c, _)) if c.cursor == cursor => c.moved_ms,
            _ => crate::utils::now_ms(),
        };
        let cursor = Collaborator {
            user_id: user.to_string(),
            device_id: device.to_string(),
            name,
            cursor,
            moved_ms,
        };
        let changed = p.cursors.get(&key).is_none_or(|(c, _)| *c != cursor);
        p.cursors.insert(key.clone(), (cursor, Instant::now()));
        if changed {
            p.bump();
        }
        if let Some(open) = &p.open {
            let _ = open.send(Msg::Heard(key, hello));
        }
    });
}

/// One open note's side: sends our cursor, keeps the peers.
async fn run(room: Room, me: UnboundedSender<Msg>, mut rx: UnboundedReceiver<Msg>) {
    let client = room.client();
    let room_id = room.room_id().to_owned();
    let mut peers: HashMap<PeerKey, Instant> = HashMap::new();
    let mut cursor: Option<Cursor> = None;
    let mut said_hello = false;
    // The hello goes out right away, with or without a cursor.
    let mut dirty = true;
    let mut last_sent = Instant::now() - THROTTLE;
    let mut heartbeat = tokio::time::interval(HEARTBEAT);
    let mut sweep = tokio::time::interval(SWEEP);

    loop {
        let wait = async {
            if dirty {
                tokio::time::sleep_until(last_sent + THROTTLE).await
            } else {
                std::future::pending().await
            }
        };
        tokio::select! {
            msg = rx.recv() => match msg {
                Some(Msg::Cursor(new)) => {
                    if cursor != new {
                        cursor = new;
                        dirty = true;
                    }
                }
                Some(Msg::Heard(peer, hello)) => {
                    let new = peers.insert(peer.clone(), Instant::now()).is_none();
                    // It just opened the note (or we didn't know it): it
                    // needs our cursor now, not at the next move.
                    if hello || new {
                        let content = cursor_content(&room_id, cursor.as_ref(), false);
                        send(&client, &[peer], content).await;
                    }
                }
                Some(Msg::Gone(peer)) => {
                    peers.remove(&peer);
                }
                Some(Msg::Leave) | None => break,
            },
            _ = wait => {}
            _ = heartbeat.tick() => {
                if said_hello {
                    let to: Vec<PeerKey> = peers.keys().cloned().collect();
                    send(&client, &to, cursor_content(&room_id, cursor.as_ref(), false)).await;
                }
            }
            _ = sweep.tick() => {
                peers.retain(|_, heard| heard.elapsed() < TTL);
                with_room(&room_id, |p| {
                    let before = p.cursors.len();
                    p.cursors.retain(|_, (_, heard)| heard.elapsed() < TTL);
                    if p.cursors.len() != before {
                        p.bump();
                    }
                });
            }
        }
        if dirty && last_sent + THROTTLE <= Instant::now() {
            dirty = false;
            last_sent = Instant::now();
            if said_hello {
                let to: Vec<PeerKey> = peers.keys().cloned().collect();
                send(
                    &client,
                    &to,
                    cursor_content(&room_id, cursor.as_ref(), false),
                )
                .await;
            } else {
                said_hello = true;
                send_to_members(&room, cursor_content(&room_id, cursor.as_ref(), true)).await;
            }
        }
    }

    // Still ours (a newer editor may have replaced it).
    with_room(&room_id, |p| {
        if p.open.as_ref().is_some_and(|tx| tx.same_channel(&me)) {
            p.open = None;
        }
    });
    if said_hello {
        let to: Vec<PeerKey> = peers.keys().cloned().collect();
        send(&client, &to, json!({ "room_id": room_id, "left": true })).await;
    }
}

fn cursor_content(room_id: &RoomId, cursor: Option<&Cursor>, hello: bool) -> Value {
    let mut content = json!({ "room_id": room_id, "hello": hello });
    if let Some((anchor, head)) = cursor {
        content["anchor"] = doc::encode(anchor).into();
        content["head"] = doc::encode(head).into();
    }
    content
}

/// To every device of the note's joined members (ours too), but this one.
async fn send_to_members(room: &Room, content: Value) {
    let client = room.client();
    let members = match room.members(RoomMemberships::JOIN).await {
        Ok(members) => members,
        Err(e) => {
            tracing::debug!(target: "piaf::notes", "cursor: no members: {e}");
            return;
        }
    };
    let mut devices: Vec<Device> = Vec::new();
    for member in members {
        let Ok(user_devices) = client.encryption().get_user_devices(member.user_id()).await else {
            continue;
        };
        devices.extend(
            user_devices
                .devices()
                .filter(|d| !is_this_device(&client, d)),
        );
    }
    send_devices(&client, devices, content).await;
}

async fn send(client: &Client, to: &[PeerKey], content: Value) {
    if to.is_empty() {
        return;
    }
    let mut devices = Vec::new();
    for (user, device) in to {
        if let Ok(Some(d)) = client.encryption().get_device(user, device).await {
            devices.push(d);
        }
    }
    send_devices(client, devices, content).await;
}

fn is_this_device(client: &Client, device: &Device) -> bool {
    client.user_id() == Some(device.user_id()) && client.device_id() == Some(device.device_id())
}

async fn send_devices(client: &Client, devices: Vec<Device>, content: Value) {
    if devices.is_empty() {
        return;
    }
    let raw = match Raw::<AnyToDeviceEventContent>::from_json_string(content.to_string()) {
        Ok(raw) => raw,
        Err(_) => return,
    };
    match client
        .encryption()
        .encrypt_and_send_raw_to_device(
            devices.iter().collect(),
            ids::CURSOR,
            raw,
            CollectStrategy::AllDevices,
        )
        .await
    {
        Ok(failures) if !failures.is_empty() => {
            tracing::debug!(target: "piaf::notes", failed = failures.len(), "cursor not sent to some devices");
        }
        Ok(_) => {}
        Err(e) => tracing::debug!(target: "piaf::notes", "cursor not sent: {e}"),
    }
}
