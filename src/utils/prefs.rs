//! App-wide on/off preferences, one small file each next to the theme's
//! (`<base>/<name>`: "1" / "0"). Read lazily on first use, written on tokio.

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
        DATA_DIR
            .get()
            .and_then(|d| d.parent())
            .map(|p| p.join(self.file))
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
        let Some(path) = self.path() else {
            return;
        };
        let file = self.file;
        let contents = if on { "1" } else { "0" };
        // Off the UI thread when there is a runtime (always, in the app).
        let save = move || {
            if let Err(e) = std::fs::write(&path, contents) {
                tracing::warn!("could not save the {file} preference: {e}");
            }
        };
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => drop(handle.spawn_blocking(save)),
            Err(_) => save(),
        }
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
