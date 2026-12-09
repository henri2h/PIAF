//! The soft keyboard on Android (`android::ime`), no-op elsewhere: desktop
//! input reaches the composer as key events.

/// What the keyboard edits: decides its layout (multiline, or a search key).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImeKind {
    Composer,
    /// Single line; the action key searches.
    Search,
    /// Single line, a password: no suggestions, nothing learnt; the action key submits.
    Password,
    /// Single line, typed as shown (a recovery key): no suggestions or autocorrect.
    Code,
    /// Single line of words, one of a form's fields: the action key goes on
    /// to the next one.
    Next,
}

/// What the keyboard did to the field's text.
pub enum ImeEvent {
    /// Insert, replacing the composition (`"\n"`: new line).
    Commit(String),
    /// The word being composed (shown in place, replaced by the next one); empty clears it.
    Preedit(String),
    /// Delete around the cursor, in UTF-16 units.
    Delete { before: usize, after: usize },
    /// Text already typed becomes the composition (UTF-16 range).
    ComposingRegion { start: usize, end: usize },
    /// Move the cursor or select (UTF-16 range).
    Select { start: usize, end: usize },
    /// The action key (search) was pressed.
    Action,
}

impl ImeEvent {
    /// For logs: never the text.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Commit(_) => "commit",
            Self::Preedit(_) => "preedit",
            Self::Delete { .. } => "delete",
            Self::ComposingRegion { .. } => "composing region",
            Self::Select { .. } => "select",
            Self::Action => "action",
        }
    }
}

#[cfg(target_os = "android")]
pub use crate::android::ime::{dismiss, drain, events, hide, reshow, show, sync};

#[cfg(not(target_os = "android"))]
mod desktop {
    use super::ImeEvent;

    pub fn events() -> tokio::sync::watch::Receiver<u64> {
        tokio::sync::watch::channel(0).1
    }
    pub fn drain() -> Vec<ImeEvent> {
        Vec::new()
    }
    pub fn show(_text: &str, _cursor: usize, _kind: super::ImeKind) -> u64 {
        0
    }
    pub fn hide(_owner: u64) {}
    pub fn reshow() {}
    pub fn dismiss() {}
    pub fn sync(_text: &str, _cursor: usize) {}
}
#[cfg(not(target_os = "android"))]
pub use desktop::*;
