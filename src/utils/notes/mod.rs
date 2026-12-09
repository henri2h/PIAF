//! Notes: one encrypted room per note (room type [`ids::NOTE`]), its text a
//! Yjs CRDT (`doc`) whose updates are timeline events, with snapshots now
//! and then so a note loads without its whole history. Edits from several
//! devices or people merge, offline edits wait in the send queue.
//!
//! Not state events: those aren't encrypted, are capped at 64 KiB, and the
//! last writer would silently win. The title is the text's first line,
//! inside the encrypted document, never the (plain-text) room name.
//!
//! - `doc`: the CRDT document and text diffs (pure).
//! - `engine`: tokio side: a task per note (load, live updates, sends,
//!   snapshots, local cache), the notes list on [`engine::receiver`].
//! - `presence`: the others' live cursors (encrypted to-device, never
//!   room events).
//! - `actions`: create, delete, share, pin.
//! - `history`: earlier versions, rebuilt from the room's events.
//! - `settings`: the people, their roles (power levels), the room's facts.

pub mod actions;
pub mod doc;
pub mod engine;
pub mod history;
pub mod presence;
pub mod settings;

use matrix_sdk::Room;

pub mod ids {
    /// `m.room.create` type of a note room.
    pub const NOTE: &str = "cc.carnot.piaf.note";
    /// `{ "update": base64 }`: a Yjs update.
    pub const UPDATE: &str = "cc.carnot.piaf.note.update";
    /// `{ "snapshot": id, "seq": n, "count": total, "data": base64 }`: one
    /// chunk of the whole document's state.
    pub const SNAPSHOT: &str = "cc.carnot.piaf.note.snapshot";
    /// To-device (Olm): where someone's cursor is in a note they have open.
    pub const CURSOR: &str = "cc.carnot.piaf.note.cursor";
}

/// Whether `room` is a note (not a chat).
pub fn is_note(room: &Room) -> bool {
    room.room_type().is_some_and(|t| t.as_str() == ids::NOTE)
}
