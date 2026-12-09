//! A note's content: a Yjs document (`yrs`) holding one text, `body`
//! (markdown; its first line is the title). Pure: no Matrix here.
//!
//! Offsets are UTF-16 code units, like Freya's text editor and Yjs in a
//! browser, so other Yjs clients read the same positions.

use std::collections::{BTreeMap, HashMap};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use yrs::undo::Options as UndoOptions;
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{
    Assoc, Doc, GetString, IndexedSequence, OffsetKind, Options, ReadTxn, StateVector, StickyIndex,
    Text, Transact, UndoManager, Update,
};

/// The text inside the document.
const BODY: &str = "body";
/// The origin of this device's edits: the only ones undo takes back.
const LOCAL: &str = "piaf.local";
/// Edits closer together than this are undone together (a burst of typing).
const UNDO_GROUP_MS: u64 = 600;

pub struct NoteDoc {
    doc: Doc,
    /// This device's edits ([`NoteDoc::edit`]); collaborators' and loaded
    /// ones stay.
    undo: UndoManager,
}

impl Default for NoteDoc {
    fn default() -> Self {
        Self::new()
    }
}

impl NoteDoc {
    pub fn new() -> Self {
        let doc = Doc::with_options(Options {
            offset_kind: OffsetKind::Utf16,
            ..Options::default()
        });
        let body = doc.get_or_insert_text(BODY);
        let mut undo = UndoManager::with_options(UndoOptions {
            capture_timeout_millis: UNDO_GROUP_MS,
            ..UndoOptions::default()
        });
        undo.expand_scope(&doc, &body);
        undo.include_origin(LOCAL);
        Self { doc, undo }
    }

    /// A document from a saved state (see [`NoteDoc::state`]).
    pub fn from_state(state: &[u8]) -> Self {
        let doc = Self::new();
        if let Err(e) = doc.apply(state) {
            tracing::warn!("notes: saved state unreadable: {e}");
        }
        doc
    }

    pub fn text(&self) -> String {
        let body = self.doc.get_or_insert_text(BODY);
        body.get_string(&self.doc.transact())
    }

    /// Merges an update (from the room, or a saved state). Returns whether
    /// the text changed.
    pub fn apply(&self, update: &[u8]) -> Result<bool, String> {
        let update = Update::decode_v1(update).map_err(|e| e.to_string())?;
        // Not the state vector: a deletion doesn't advance it.
        let before = self.text();
        self.doc
            .transact_mut()
            .apply_update(update)
            .map_err(|e| e.to_string())?;
        Ok(self.text() != before)
    }

    /// Applies `change` (UTF-16 positions in the current text); returns the
    /// update to send, `None` if nothing changed.
    pub fn edit(&self, change: &TextChange) -> Option<Vec<u8>> {
        if change.is_empty() {
            return None;
        }
        let body = self.doc.get_or_insert_text(BODY);
        let mut txn = self.doc.transact_mut_with(LOCAL);
        let len = body.len(&txn);
        let start = (change.start as u32).min(len);
        let removed = (change.removed as u32).min(len - start);
        if removed > 0 {
            body.remove_range(&mut txn, start, removed);
        }
        if !change.inserted.is_empty() {
            body.insert(&mut txn, start, &change.inserted);
        }
        let update = txn.encode_update_v1();
        drop(txn);
        Some(update)
    }

    pub fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }

    /// Takes back this device's last edit (collaborators' stay); returns the
    /// update to send, `None` if there was nothing to undo.
    pub fn undo(&mut self) -> Option<Vec<u8>> {
        self.undo_redo(true)
    }

    /// Puts back what [`NoteDoc::undo`] took back.
    pub fn redo(&mut self) -> Option<Vec<u8>> {
        self.undo_redo(false)
    }

    fn undo_redo(&mut self, undo: bool) -> Option<Vec<u8>> {
        let before = self.doc.transact().state_vector();
        let changed = if undo {
            self.undo.undo_blocking()
        } else {
            self.undo.redo_blocking()
        };
        changed.then(|| self.doc.transact().encode_diff_v1(&before))
    }

    /// Ends the current undo step: the next edit is undone on its own (a
    /// formatting button, a table).
    pub fn end_undo_step(&mut self) {
        self.undo.reset();
    }

    /// Everything, as one update: the snapshot and the local cache.
    pub fn state(&self) -> Vec<u8> {
        self.doc
            .transact()
            .encode_state_as_update_v1(&StateVector::default())
    }

    /// A position in the text that follows concurrent edits (a Yjs sticky
    /// index, encoded): where a collaborator's cursor is.
    pub fn sticky(&self, index: usize) -> Option<Vec<u8>> {
        let body = self.doc.get_or_insert_text(BODY);
        let txn = self.doc.transact();
        let index = (index as u32).min(body.len(&txn));
        body.sticky_index(&txn, index, Assoc::After)
            .map(|s| s.encode_v1())
    }

    /// Where a [`NoteDoc::sticky`] position is now (UTF-16); `None` while the
    /// text it points into hasn't arrived.
    pub fn resolve(&self, sticky: &[u8]) -> Option<usize> {
        let sticky = StickyIndex::decode_v1(sticky).ok()?;
        let _ = self.doc.get_or_insert_text(BODY);
        let txn = self.doc.transact();
        sticky.get_offset(&txn).map(|o| o.index as usize)
    }

    /// What this document has that `other` lacks (edits, deletions); `None`
    /// when nothing. A diff always carries the whole delete set, so it is
    /// tried on a copy of `other`.
    pub fn missing_from(&self, other: &NoteDoc) -> Option<Vec<u8>> {
        let sv = other.doc.transact().state_vector();
        let diff = self.doc.transact().encode_diff_v1(&sv);
        let copy = NoteDoc::from_state(&other.state());
        copy.apply(&diff).ok()?;
        let changed = copy.text() != other.text() || copy.doc.transact().state_vector() != sv;
        changed.then_some(diff)
    }
}

/// Several updates as one (a batch of keystrokes sent as one event).
pub fn merge(updates: &[Vec<u8>]) -> Option<Vec<u8>> {
    match updates {
        [] => None,
        [one] => Some(one.clone()),
        many => yrs::merge_updates_v1(many).ok(),
    }
}

/// One replaced range of a text, in UTF-16 units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextChange {
    pub start: usize,
    pub removed: usize,
    pub inserted: String,
}

impl TextChange {
    pub fn is_empty(&self) -> bool {
        self.removed == 0 && self.inserted.is_empty()
    }

    fn inserted_len(&self) -> usize {
        self.inserted.encode_utf16().count()
    }

    /// Where `pos` (in the text before) is after the change.
    pub fn map(&self, pos: usize) -> usize {
        if pos <= self.start {
            pos
        } else if pos >= self.start + self.removed {
            pos - self.removed + self.inserted_len()
        } else {
            self.start + self.inserted_len()
        }
    }

    /// This change, made on the same text as `other`, moved to apply after
    /// it (two single-range edits: an overlap keeps both, ours after theirs).
    pub fn after(&self, other: &TextChange) -> TextChange {
        let end = self.start + self.removed;
        let other_end = other.start + other.removed;
        let start = other.map(self.start);
        let removed = if end <= other.start || self.start >= other_end {
            self.removed
        } else {
            // What of ours other didn't already remove.
            let overlap = end.min(other_end) - self.start.max(other.start);
            self.removed - overlap
        };
        TextChange {
            start,
            removed,
            inserted: self.inserted.clone(),
        }
    }
}

/// The single range replaced from `old` to `new` (common prefix and suffix).
pub fn diff(old: &str, new: &str) -> TextChange {
    let a: Vec<u16> = old.encode_utf16().collect();
    let b: Vec<u16> = new.encode_utf16().collect();
    let mut prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    // Never split a surrogate pair (two emoji share their first unit).
    if prefix > 0 && is_high_surrogate(a.get(prefix - 1).copied()) {
        prefix -= 1;
    }
    let max_suffix = a.len().min(b.len()) - prefix;
    let mut suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_suffix)
        .take_while(|(x, y)| x == y)
        .count();
    if suffix > 0 && is_low_surrogate(a.get(a.len() - suffix).copied()) {
        suffix -= 1;
    }
    TextChange {
        start: prefix,
        removed: a.len() - prefix - suffix,
        inserted: String::from_utf16_lossy(&b[prefix..b.len() - suffix]),
    }
}

fn is_high_surrogate(unit: Option<u16>) -> bool {
    matches!(unit, Some(0xD800..=0xDBFF))
}

fn is_low_surrogate(unit: Option<u16>) -> bool {
    matches!(unit, Some(0xDC00..=0xDFFF))
}

/// Words shown before a search's match in its snippet.
const SNIPPET_LEAD: usize = 24;

/// Where `query` (lowercase) is in the text, case ignored: the line holding
/// it as plain text, cut to start a little before the match. `None` if the
/// text doesn't hold it.
pub fn search_snippet(text: &str, query: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = crate::utils::markdown_edit::plain(line).trim().to_string();
        let lower = line.to_lowercase();
        // Lowercasing can change lengths: cut by characters, counted in the
        // lowercase line.
        let byte = lower.find(query)?;
        let chars_before = lower[..byte].chars().count();
        Some(if chars_before > SNIPPET_LEAD {
            let skip = chars_before - SNIPPET_LEAD;
            format!("…{}", line.chars().skip(skip).collect::<String>())
        } else {
            line
        })
    })
}

/// The title (first non-empty line) and a preview (the next lines, joined),
/// as plain text.
pub fn title_and_preview(text: &str) -> (String, String) {
    // Without the markdown syntax: "Groceries", not "# **Groceries**".
    use crate::utils::markdown_edit::{Block, plain, style_line};
    let mut lines = text.lines().filter_map(|l| {
        let line = plain(l).trim().to_string();
        (!line.is_empty()).then_some((l, line))
    });
    let title = lines.next().map(|(_, line)| line).unwrap_or_default();
    // One line on the list: lines apart with " · ", tasks with their box.
    let mut preview = String::new();
    for (raw, line) in lines {
        if preview.len() > 160 {
            break;
        }
        if !preview.is_empty() {
            preview.push_str(" · ");
        }
        match style_line(raw).block {
            Block::Task(true) => preview.push_str("☑ "),
            Block::Task(false) => preview.push_str("☐ "),
            _ => {}
        }
        preview.push_str(&line);
    }
    (title, preview)
}

pub fn encode(bytes: &[u8]) -> String {
    B64.encode(bytes)
}

pub fn decode(text: &str) -> Option<Vec<u8>> {
    B64.decode(text).ok()
}

/// Raw bytes per snapshot chunk: base64 (×4/3), then the encrypted event's
/// own base64 (×4/3 again) must stay under the 64 KiB event limit.
pub const CHUNK_BYTES: usize = 30_000;

pub fn chunks(state: &[u8]) -> Vec<String> {
    if state.is_empty() {
        return vec![String::new()];
    }
    state.chunks(CHUNK_BYTES).map(encode).collect()
}

/// Collects snapshot chunks (they may arrive in any order, with gaps).
#[derive(Default)]
pub struct Snapshots {
    parts: HashMap<String, (usize, BTreeMap<usize, Vec<u8>>)>,
}

impl Snapshots {
    /// Adds a chunk; returns the whole snapshot once its last chunk is in.
    pub fn add(&mut self, id: &str, seq: usize, count: usize, data: Vec<u8>) -> Option<Vec<u8>> {
        if count == 0 || seq >= count {
            return None;
        }
        let (expected, parts) = self
            .parts
            .entry(id.to_string())
            .or_insert_with(|| (count, BTreeMap::new()));
        parts.insert(seq, data);
        if parts.len() < *expected {
            return None;
        }
        let (_, parts) = self.parts.remove(id)?;
        Some(parts.into_values().flatten().collect())
    }
}
