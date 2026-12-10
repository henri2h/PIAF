//! Content shared to the app by others (Android's share sheet: `ACTION_SEND`):
//! text and files wait in [`incoming`] until a room is picked
//! (`ShareTarget`), then in that room's inbox until its composer takes them
//! (text into the composer, files one by one into the attachment preview).

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use tokio::sync::watch;

use crate::utils::media::PickedFile;

/// What was shared: a text (a link, a quote), files, or both.
#[derive(Default)]
pub struct Shared {
    pub text: Option<String>,
    pub files: Vec<PickedFile>,
}

impl Shared {
    pub fn is_empty(&self) -> bool {
        self.text.as_deref().is_none_or(|t| t.trim().is_empty()) && self.files.is_empty()
    }

    /// "2 photos", "A file", "Text": the picker's subtitle.
    pub fn summary(&self) -> String {
        let images = self
            .files
            .iter()
            .filter(|f| f.mime.type_() == mime::IMAGE)
            .count();
        let videos = self
            .files
            .iter()
            .filter(|f| f.mime.type_() == mime::VIDEO)
            .count();
        let files = self.files.len();
        let plural = |n: usize, one: &str, many: &str| {
            if n == 1 {
                format!("1 {one}")
            } else {
                format!("{n} {many}")
            }
        };
        if files == 0 {
            return self.text.clone().unwrap_or_default();
        }
        if images == files {
            plural(files, "photo", "photos")
        } else if videos == files {
            plural(files, "video", "videos")
        } else if files == 1 {
            self.files[0].file_name.clone()
        } else {
            plural(files, "file", "files")
        }
    }
}

/// Shared content waiting for a room. `LazyLock`: Android can deliver the
/// share before `app::state::init` runs.
static INCOMING: LazyLock<watch::Sender<Option<Arc<Mutex<Shared>>>>> =
    LazyLock::new(|| watch::Sender::new(None));

/// Shared content handed to a room, until its composer takes it.
static FOR_ROOM: LazyLock<Mutex<HashMap<String, Shared>>> = LazyLock::new(Default::default);
/// Bumped when a room's inbox fills: composers check theirs.
static DELIVERED: LazyLock<watch::Sender<u64>> = LazyLock::new(|| watch::Sender::new(0));

/// Being received (several JNI calls: text, then each file), published by [`finish`].
static BUILDING: Mutex<Option<Shared>> = Mutex::new(None);

pub fn begin(text: Option<String>) {
    *BUILDING.lock().unwrap() = Some(Shared {
        text,
        files: Vec::new(),
    });
}

pub fn add_file(file: PickedFile) {
    if let Some(shared) = BUILDING.lock().unwrap().as_mut() {
        shared.files.push(file);
    }
}

pub fn finish() {
    let Some(shared) = BUILDING.lock().unwrap().take() else {
        return;
    };
    if shared.is_empty() {
        tracing::info!("share: nothing readable was shared");
        return;
    }
    INCOMING.send_replace(Some(Arc::new(Mutex::new(shared))));
}

/// Shared content waiting for a room to be picked.
pub fn incoming() -> watch::Receiver<Option<Arc<Mutex<Shared>>>> {
    INCOMING.subscribe()
}

/// Drops what's waiting (the picker was dismissed).
pub fn cancel() {
    INCOMING.send_replace(None);
}

/// Hands what's waiting to `room_id`'s composer.
pub fn deliver_to(room_id: &str) {
    let Some(shared) = INCOMING.send_replace(None) else {
        return;
    };
    let shared = std::mem::take(&mut *shared.lock().unwrap());
    let mut rooms = FOR_ROOM.lock().unwrap();
    let inbox = rooms.entry(room_id.to_string()).or_default();
    if let Some(text) = shared.text {
        inbox.text = Some(match inbox.text.take() {
            Some(before) => format!("{before}\n{text}"),
            None => text,
        });
    }
    inbox.files.extend(shared.files);
    drop(rooms);
    DELIVERED.send_modify(|n| *n += 1);
}

/// Ticks when a room's inbox fills.
pub fn delivered() -> watch::Receiver<u64> {
    DELIVERED.subscribe()
}

/// The text shared to `room_id`, once.
pub fn take_text(room_id: &str) -> Option<String> {
    let mut rooms = FOR_ROOM.lock().unwrap();
    let text = rooms.get_mut(room_id)?.text.take();
    if rooms.get(room_id).is_some_and(Shared::is_empty) {
        rooms.remove(room_id);
    }
    text
}

/// The next file shared to `room_id`, once.
pub fn take_file(room_id: &str) -> Option<PickedFile> {
    let mut rooms = FOR_ROOM.lock().unwrap();
    let inbox = rooms.get_mut(room_id)?;
    if inbox.files.is_empty() {
        return None;
    }
    let file = inbox.files.remove(0);
    if inbox.is_empty() {
        rooms.remove(room_id);
    }
    Some(file)
}
