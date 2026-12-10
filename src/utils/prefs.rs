//! App-wide on/off preferences, one small file each next to the theme's
//! (`<base>/<name>`: "1" / "0", or a word for a [`ChoicePref`]). Read lazily
//! on first use, written on tokio.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::utils::matrix::DATA_DIR;

const UNLOADED: u8 = 0;
const OFF: u8 = 1;
const ON: u8 = 2;

pub struct BoolPref {
    file: &'static str,
    default: bool,
    value: AtomicU8,
}

impl BoolPref {
    const fn new(file: &'static str, default: bool) -> Self {
        Self {
            file,
            default,
            value: AtomicU8::new(UNLOADED),
        }
    }

    fn path(&self) -> Option<std::path::PathBuf> {
        pref_path(self.file)
    }

    pub fn get(&self) -> bool {
        match self.value.load(Ordering::Relaxed) {
            ON => true,
            OFF => false,
            _ => {
                let saved = self
                    .path()
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .map(|s| s.trim() == "1");
                let value = saved.unwrap_or(self.default);
                // Before the data dir is known, don't cache the default.
                if self.path().is_some() {
                    self.value
                        .store(if value { ON } else { OFF }, Ordering::Relaxed);
                }
                value
            }
        }
    }

    pub fn set(&'static self, on: bool) {
        if self.get() == on {
            return;
        }
        self.value
            .store(if on { ON } else { OFF }, Ordering::Relaxed);
        save(self.file, if on { "1" } else { "0" }.to_string());
    }
}

/// Where the preference `file` is saved: next to the theme's, once the data
/// dir is known.
fn pref_path(file: &str) -> Option<std::path::PathBuf> {
    DATA_DIR
        .get()
        .and_then(|d| d.parent())
        .map(|p| p.join(file))
}

/// Writes a preference, off the UI thread when there is a runtime (always, in
/// the app).
fn save(file: &'static str, contents: String) {
    let Some(path) = pref_path(file) else {
        return;
    };
    let write = move || {
        if let Err(e) = std::fs::write(&path, contents) {
            tracing::warn!("could not save the {file} preference: {e}");
        }
    };
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => drop(handle.spawn_blocking(write)),
        Err(_) => write(),
    }
}

/// Public read receipts (`m.read`); off: private ones (`m.read.private`), so
/// unread counts still follow on this account's devices.
pub static SEND_READ_RECEIPTS: BoolPref = BoolPref::new("send_read_receipts_pref", true);
/// "Typing…" notices to the others.
pub static SEND_TYPING: BoolPref = BoolPref::new("send_typing_pref", true);
/// Desktop notifications from this device (push rules still decide which).
pub static DESKTOP_NOTIFICATIONS: BoolPref = BoolPref::new("desktop_notifications_pref", true);
/// Advanced: state changes the timeline normally hides (names, avatars,
/// topics, power levels…) and events it can't read.
pub static SHOW_HIDDEN_EVENTS: BoolPref = BoolPref::new("show_hidden_events_pref", false);

/// An app-wide choice saved as a short word (`<base>/<name>`), read lazily on
/// first use and written on tokio, like [`BoolPref`].
pub struct ChoicePref {
    file: &'static str,
    default: &'static str,
    value: std::sync::Mutex<Option<String>>,
}

impl ChoicePref {
    pub(crate) const fn new(file: &'static str, default: &'static str) -> Self {
        Self {
            file,
            default,
            value: std::sync::Mutex::new(None),
        }
    }

    fn path(&self) -> Option<std::path::PathBuf> {
        pref_path(self.file)
    }

    pub fn get(&self) -> String {
        let mut value = self.value.lock().unwrap();
        if let Some(v) = &*value {
            return v.clone();
        }
        let saved = self
            .path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let v = saved.unwrap_or_else(|| self.default.to_string());
        // Before the data dir is known, don't cache the default.
        if self.path().is_some() {
            *value = Some(v.clone());
        }
        v
    }

    pub fn set(&'static self, choice: &str) {
        if self.get() == choice {
            return;
        }
        *self.value.lock().unwrap() = Some(choice.to_string());
        save(self.file, choice.to_string());
    }
}
