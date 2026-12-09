//! A note's text: a multiline editor (Freya's `UseEditable`, the composer's
//! lines and soft keyboard bridge) kept in step with the note's CRDT document.
//!
//! The editor and the document agree on `synced`. Whenever either moved away
//! from it (typing, a collaborator's update), [`reconcile`] applies the
//! editor's change to the document (moved past the remote one), then brings
//! the editor to the merged text, the cursor kept in place.
//!
//! Live cursors: ours goes to the others through `presence` after every
//! change (as positions in the document), theirs are drawn over the lines
//! (who is here: `HereNow`, from the page).
//!
//! Tables show as grids (`TableCard`) except while the cursor is in them, and
//! are edited in `TableSheet`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use freya::prelude::*;
use freya::text_edit::*;

use super::format_bar::{FormatBar, selection_of};
use super::slash_menu::{self, COMMANDS, SlashMenu};
use super::table_card::TableCard;
use super::table_sheet::TableSheet;
use crate::ui::components::RemoteMark;
use crate::ui::pages::room::{ComposeLine, use_composer_ime};
use crate::utils::haptics::{self, Haptic};
use crate::utils::ime_edit::{Composing, finish_composition};
use crate::utils::markdown_edit::{self, Block, Edit, Inline, Table};
use crate::utils::notes::doc::{self, NoteDoc};
use crate::utils::notes::engine::OpenNote;
use crate::utils::notes::presence::{self, Collaborator};
use crate::utils::{id_color, now_ms, use_app_colors, use_watch_tick};

const PAD: f32 = 20.;
const LINE_H: f32 = 24.;
const TITLE_SIZE: f32 = 24.;
/// A collaborator's name shows over their caret this long after it moved.
const TAG_MS: u64 = 2500;
/// The height noted for a line drawn by a `TableCard` (the card's height is
/// its first line's).
const HIDDEN: f32 = -1.;
/// A new table: columns, rows under the header.
const NEW_TABLE: (usize, usize) = (3, 2);

/// The table being edited in the sheet.
#[derive(Clone, PartialEq)]
struct TableTarget {
    /// A position (UTF-16) in the table, or where a new one goes.
    at: usize,
    table: Table,
    existing: bool,
}

#[derive(PartialEq)]
pub(super) struct NoteEditor {
    pub note: OpenNote,
    /// An empty note opens with the keyboard up.
    pub focus_if_empty: bool,
}

/// Merges what the editor and the document each did since `synced`.
fn reconcile(
    mut editable: UseEditable,
    synced: &RefCell<String>,
    note: &OpenNote,
    preedit: &Composing,
) {
    let editor_text = editable.editor().peek().rope().to_string();
    let base = synced.borrow().clone();
    let doc = note.doc.lock().unwrap();
    let doc_text = doc.text();
    if editor_text == base && doc_text == base {
        return;
    }
    let local = doc::diff(&base, &editor_text);
    if !local.is_empty() {
        let remote = doc::diff(&base, &doc_text);
        let change = if remote.is_empty() {
            local
        } else {
            local.after(&remote)
        };
        if let Some(update) = doc.edit(&change) {
            note.local(update);
        }
    }
    let merged = doc.text();
    drop(doc);
    if merged != editor_text {
        // A collaborator's change: the keyboard's word in progress ends.
        finish_composition(preedit);
        let change = doc::diff(&editor_text, &merged);
        let mut editor = editable.editor_mut().write();
        let cursor = editor.cursor_pos();
        let (from, to) = editor.get_selection_range().unwrap_or((cursor, cursor));
        if change.removed > 0 {
            editor.remove(change.start..change.start + change.removed);
        }
        if !change.inserted.is_empty() {
            editor.insert(&change.inserted, change.start);
        }
        let (from, to) = (change.map(from), change.map(to));
        *editor.selection_mut() = if from == to {
            TextSelection::new_cursor(from)
        } else {
            TextSelection::new_range((from, to))
        };
    }
    *synced.borrow_mut() = merged;
}

/// Undo (or redo) of this device's edits, in the document: a collaborator's
/// changes in between stay. The editor then takes the text like a remote
/// change, the cursor at what changed.
fn undo_redo(
    editable: UseEditable,
    synced: &RefCell<String>,
    note: &OpenNote,
    preedit: &Composing,
    undo: bool,
) {
    finish_composition(preedit);
    // What was just typed is in the document first (it is undone too).
    reconcile(editable, synced, note, preedit);
    let before = synced.borrow().clone();
    let update = {
        let mut doc = note.doc.lock().unwrap();
        doc.end_undo_step();
        if undo { doc.undo() } else { doc.redo() }
    };
    let Some(update) = update else {
        return;
    };
    note.local(update);
    reconcile(editable, synced, note, preedit);
    let change = doc::diff(&before, &synced.borrow());
    let at = change.start + change.inserted.encode_utf16().count();
    let mut editable = editable;
    *editable.editor_mut().write().selection_mut() = TextSelection::new_cursor(at);
}

/// Starts a new undo step: what a button or a tap does is undone on its own.
fn end_undo_step(note: &OpenNote) {
    note.doc.lock().unwrap().end_undo_step();
}

/// Tells the others where our cursor is. Called after [`reconcile`]: the
/// editor's positions are then the document's.
fn share_cursor(editable: UseEditable, note: &OpenNote) {
    let (anchor, head) = selection_of(&editable.editor().peek());
    let doc = note.doc.lock().unwrap();
    note.presence
        .set_cursor(doc.sticky(anchor).zip(doc.sticky(head)));
}

/// Replaces a range of the editor's text and sets its selection (the
/// formatting bar, shortcuts, list continuation); `reconcile` then takes it
/// to the document like any typing.
fn apply_edit(mut editable: UseEditable, edit: &Edit) {
    let mut editor = editable.editor_mut().write();
    if edit.removed > 0 {
        editor.remove(edit.start..edit.start + edit.removed);
    }
    if !edit.inserted.is_empty() {
        editor.insert(&edit.inserted, edit.start);
    }
    let (anchor, head) = edit.selection;
    *editor.selection_mut() = if anchor == head {
        TextSelection::new_cursor(head)
    } else {
        TextSelection::new_range((anchor, head))
    };
}

/// The table at the cursor, else a new one there.
fn table_target_at(editable: UseEditable) -> TableTarget {
    let editor = editable.editor().peek();
    let text = editor.rope().to_string();
    let at = selection_of(&editor).1;
    match markdown_edit::table_at(&text, at) {
        Some(table) => TableTarget {
            at,
            table,
            existing: true,
        },
        None => TableTarget {
            at,
            table: Table::empty(NEW_TABLE.0, NEW_TABLE.1),
            existing: false,
        },
    }
}

/// Right after Enter (from any source: keys, the soft keyboard): a list goes
/// on, an empty item ends it, a table gets a row, a "/" menu's first block
/// starts. A Tab typed in a table (the soft keyboard types it as text) goes
/// to the next cell instead. Returns whether the "/" menu asked for a table
/// (the sheet opens).
fn continue_block(editable: UseEditable, synced: &RefCell<String>, preedit: &Composing) -> bool {
    let mut open_table = false;
    let edits = {
        let editor = editable.editor().peek();
        let (anchor, head) = selection_of(&editor);
        if anchor != head || head == 0 {
            return false;
        }
        let text = editor.rope().to_string();
        let base = synced.borrow();
        if text.len() != base.len() + 1 {
            return false;
        }
        // The character just before the cursor, the only change. Not by
        // diffing: a newline typed before another one diffs as the later.
        let typed = editor.utf16_cu_to_char(head - 1);
        let (Some(typed_at), Some(typed)) = (
            editor.rope().try_char_to_byte(typed).ok(),
            editor.rope().get_char(typed).filter(char::is_ascii),
        ) else {
            return false;
        };
        if base[..typed_at] != text[..typed_at] || base[typed_at..] != text[typed_at + 1..] {
            return false;
        }
        let mut typed_text = [0u8; 4];
        let typed = &*typed.encode_utf8(&mut typed_text);
        let slash = markdown_edit::slash_query(&base, head - 1)
            .and_then(|(slash, query)| Some((slash, *slash_menu::matches(&query).first()?)));
        let unenter = Edit {
            start: head - 1,
            removed: 1,
            inserted: String::new(),
            selection: (head - 1, head - 1),
        };
        match typed {
            // The newline goes, the block replaces "/word".
            "\n" if let Some((slash, command)) = slash => {
                let command = &COMMANDS[command];
                open_table = command.is_table();
                vec![unenter, command.edit(&base, slash, head - 1)]
            }
            "\n" => markdown_edit::continue_block(&text, head - 1)
                .into_iter()
                .collect(),
            // The tab goes, then the step (made on the text without it).
            "\t" => match markdown_edit::table_step(&base, head - 1, false) {
                Some(step) => vec![unenter, step],
                None => Vec::new(),
            },
            _ => Vec::new(),
        }
    };
    if !edits.is_empty() {
        finish_composition(preedit);
        for edit in &edits {
            apply_edit(editable, edit);
        }
    }
    open_table
}

/// A line's font size and weight: the title (first line), then headings.
fn line_font(index: usize, block: Block) -> (f32, bool) {
    match (index, block) {
        (0, _) => (TITLE_SIZE, true),
        (_, Block::Heading(1)) => (22., true),
        (_, Block::Heading(2)) => (19., true),
        (_, Block::Heading(_)) => (17., true),
        _ => (16., false),
    }
}

/// The others' carets and selections, per line of the editor's text.
fn remote_marks(
    editor: &RopeEditor,
    doc: &NoteDoc,
    people: &[Collaborator],
    now: u64,
) -> Vec<Vec<RemoteMark>> {
    let mut lines = vec![Vec::new(); editor.len_lines().max(1)];
    let len = editor.char_to_utf16_cu(editor.rope().len_chars());
    let line_start = |line: usize| editor.char_to_utf16_cu(editor.line_to_char(line));
    let line_of = |pos: usize| editor.char_to_line(editor.utf16_cu_to_char(pos));
    for person in people {
        let Some((anchor, head)) = &person.cursor else {
            continue;
        };
        // Not resolvable while the text they point into hasn't arrived.
        let (Some(anchor), Some(head)) = (doc.resolve(anchor), doc.resolve(head)) else {
            continue;
        };
        let (anchor, head) = (anchor.min(len), head.min(len));
        let color = id_color(&person.user_id);
        let caret_line = line_of(head);
        if let Some(marks) = lines.get_mut(caret_line) {
            marks.push(RemoteMark {
                caret: Some(head - line_start(caret_line)),
                selection: None,
                color,
                tag: (now.saturating_sub(person.moved_ms) < TAG_MS).then(|| person.name.clone()),
            });
        }
        let (from, to) = (anchor.min(head), anchor.max(head));
        if from == to {
            continue;
        }
        for line in line_of(from)..=line_of(to) {
            let start = line_start(line);
            let end = start + editor.line(line).map(|l| l.utf16_len()).unwrap_or(0);
            let (a, b) = (from.max(start), to.min(end));
            if a < b
                && let Some(marks) = lines.get_mut(line)
            {
                marks.push(RemoteMark {
                    caret: None,
                    selection: Some((a - start, b - start)),
                    color,
                    tag: None,
                });
            }
        }
    }
    lines
}

fn row_height(heights: &[f32], i: usize) -> f32 {
    match heights.get(i).copied() {
        Some(HIDDEN) => 0.,
        Some(h) if h > 0. => h,
        _ => LINE_H,
    }
}

impl Component for NoteEditor {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let note = self.note.clone();
        let initial = use_hook({
            let note = note.clone();
            move || note.doc.lock().unwrap().text()
        });
        let synced = use_hook({
            let initial = initial.clone();
            move || Rc::new(RefCell::new(initial))
        });
        let editable = use_editable(
            {
                let initial = initial.clone();
                move || initial.clone()
            },
            EditableConfig::new,
        );
        let a11y_id = use_a11y();
        let focus = use_focus(a11y_id);
        let touch = use_touch_edit();
        let preedit: Composing = use_hook(|| Rc::new(RefCell::new(None)));
        let line_heights: State<Vec<f32>> = use_state(Vec::new);
        let scroll = use_scroll_controller(ScrollConfig::default);
        let mut viewport = use_state(|| 0f32);
        let mut table_target: State<Option<TableTarget>> = use_state(|| None);

        // Ours goes with every change below; the preview has none.
        {
            let presence = note.presence.clone();
            use_drop(move || presence.set_cursor(None));
        }
        // Theirs: re-resolved when they move and when the text changes.
        let presence_changes = use_hook({
            let room_id = note.room.room_id().to_owned();
            move || presence::changes(&room_id)
        });
        let presence_tick = use_watch_tick(&presence_changes);
        let remote_tick = use_watch_tick(&note.remote);
        // Name tags hide a while after a move.
        let mut tag_tick = use_state(|| 0u64);

        // Typing (any source: keys, the soft keyboard, paste, undo), and
        // cursor moves.
        {
            let (synced, note, preedit) = (synced.clone(), note.clone(), preedit.clone());
            use_side_effect(move || {
                let _ = editable.editor().read();
                if continue_block(editable, &synced, &preedit) {
                    table_target.set(Some(table_target_at(editable)));
                }
                reconcile(editable, &synced, &note, &preedit);
                share_cursor(editable, &note);
            });
        }
        // The room changed the text.
        {
            let (synced, note, preedit) = (synced.clone(), note.clone(), preedit.clone());
            use_hook(move || {
                let remote = note.remote.clone();
                crate::utils::bridge_watch(&remote, move |_| {
                    reconcile(editable, &synced, &note, &preedit)
                });
            });
        }
        // Leaving sends what is still batched.
        {
            let note = note.clone();
            use_drop(move || note.flush());
        }
        let focus_if_empty = self.focus_if_empty && initial.is_empty();
        use_side_effect_with_deps(&focus_if_empty, move |&focus| {
            if focus {
                a11y_id.request_focus();
            }
        });

        use_composer_ime(editable, focus, preedit.clone());
        // Leaving for the preview or a sheet unmounts it focused: Freya only
        // hides the keyboard once focus moves, so it goes here.
        use_drop(move || {
            if focus.peek().is_focused() {
                crate::utils::ime::dismiss();
            }
        });
        let is_focused = focus().is_focused();

        // Keeps the cursor's row in view (typing at the end, the keyboard up).
        use_side_effect(move || {
            let editor = editable.editor().read();
            let heights = line_heights.read();
            let viewport = *viewport.read();
            if viewport <= 0. || !focus.peek().is_focused() {
                return;
            }
            let row = editor.cursor_row();
            let row_len = editor.line(row).map(|l| l.utf16_len()).unwrap_or(0);
            let fraction = if row_len == 0 {
                0.
            } else {
                editor.cursor_col() as f32 / row_len as f32
            };
            let line_top: f32 = PAD + (0..row).map(|i| row_height(&heights, i)).sum::<f32>();
            let top = line_top + fraction * (row_height(&heights, row) - LINE_H).max(0.);
            let bottom = top + LINE_H + PAD;
            let mut scroll = scroll;
            let (_, y) = Into::<(f64, f64)>::into(scroll);
            let view_top = y as f32;
            let target = if top - PAD < view_top {
                (top - PAD).max(0.)
            } else if bottom > view_top + viewport {
                bottom - viewport
            } else {
                return;
            };
            if (f64::from(target) - y).abs() > 0.5 {
                scroll.scroll_to_y(f64::from(target));
            }
        });

        let on_key_down = {
            let (synced, note, preedit) = (synced.clone(), note.clone(), preedit.clone());
            move |e: Event<KeyboardEventData>| {
                finish_composition(&preedit);
                if e.key == Key::Named(NamedKey::Escape) {
                    a11y_id.request_unfocus();
                    return;
                }
                touch.show_menu(false);
                // The document's undo, not the editor's: it knows which
                // edits are ours.
                if let Some(undo) = history_shortcut(&e) {
                    undo_redo(editable, &synced, &note, &preedit, undo);
                    return;
                }
                if let Some(edit) = shortcut_edit(editable, &e) {
                    apply_edit(editable, &edit);
                    return;
                }
                let mut editable = editable;
                editable.process_event(EditableEvent::KeyDown {
                    key: &e.key,
                    modifiers: e.modifiers,
                    editor_line: None,
                    holder: None,
                });
            }
        };
        let on_key_up = move |e: Event<KeyboardEventData>| {
            let mut editable = editable;
            editable.process_event(EditableEvent::KeyUp { key: &e.key });
        };
        let on_global_pointer_up = move |e: Event<PointerEventData>| {
            let mut editable = editable;
            editable.process_event(EditableEvent::Release);
            if matches!(*e, PointerEventData::Touch(_)) {
                touch.touch_end(editable.editor().peek().has_any_selection());
            }
        };

        let edit_menu = (is_focused && touch.is_menu_shown()).then(|| {
            let has_selection = editable.editor().read().has_any_selection();
            let preedit = preedit.clone();
            let on_action = move |action: EditAction| {
                finish_composition(&preedit);
                action.apply(editable);
                touch.show_menu(action == EditAction::SelectAll);
            };
            rect()
                .position(Position::new_absolute().top(8.).left(PAD))
                .layer(1000)
                .child(EditMenu::new(
                    EditAction::available(has_selection, true),
                    on_action,
                ))
        });

        let _ = (presence_tick.read(), remote_tick.read(), tag_tick.read());
        let people = presence::cursors(note.room.room_id());
        let now = now_ms();
        let (
            line_count,
            is_empty,
            mut marks,
            mut styles,
            tables,
            table_texts,
            table_starts,
            slash_matches,
        ) = {
            let editor = editable.editor().read();
            let marks = remote_marks(&editor, &note.doc.lock().unwrap(), &people, now);
            let line_count = editor.len_lines().max(1);
            let lines: Vec<String> = (0..line_count)
                .map(|i| {
                    editor
                        .line(i)
                        .map(|l| l.text.to_string())
                        .unwrap_or_default()
                })
                .collect();
            let styles = markdown_edit::style_lines(lines.iter().map(String::as_str));
            let (anchor, head) = selection_of(&editor);
            let slash_matches = (is_focused && anchor == head)
                .then(|| markdown_edit::slash_query(&lines.concat(), head))
                .flatten()
                .map(|(_, query)| slash_menu::matches(&query))
                .filter(|matches| !matches.is_empty());
            // Grids, but the one being typed in (its lines are the text).
            let cursor_row = editor.cursor_row();
            let tables: Vec<_> = markdown_edit::table_blocks(
                &styles,
                &lines.iter().map(String::as_str).collect::<Vec<_>>(),
            )
            .into_iter()
            .filter(|b| !(is_focused && b.contains(&cursor_row)))
            .collect();
            // Per table, by its first line: its rows' text, and a position
            // in it.
            let mut table_texts = vec![Vec::new(); line_count];
            let mut table_starts = vec![0; line_count];
            for block in &tables {
                table_texts[block.start] = lines[block.clone()]
                    .iter()
                    .map(|l| l.trim_end_matches(['\n', '\r']).to_string())
                    .collect::<Vec<_>>();
                table_starts[block.start] =
                    editor.char_to_utf16_cu(editor.line_to_char(block.start));
            }
            (
                line_count,
                editor.rope().len_chars() == 0,
                marks,
                styles,
                tables,
                table_texts,
                table_starts,
                slash_matches,
            )
        };
        let next_tag_end = people
            .iter()
            .map(|p| p.moved_ms + TAG_MS)
            .filter(|end| *end > now)
            .min();
        use_side_effect_with_deps(&next_tag_end, move |end| {
            if let Some(end) = *end {
                spawn(async move {
                    timer(Duration::from_millis(end.saturating_sub(now_ms()))).await;
                    *tag_tick.write() += 1;
                });
            }
        });
        let placeholder = is_empty.then(|| {
            rect()
                .position(Position::new_absolute().top(0.).left(0.))
                .vertical()
                .spacing(6.)
                .child(
                    label()
                        .text("Title")
                        .font_size(TITLE_SIZE)
                        .font_weight(FontWeight::BOLD)
                        .color(c.on_surface_muted),
                )
                .child(
                    label()
                        .text("Start writing… The bar below adds headings, lists, tables")
                        .font_size(16.)
                        .color(c.on_surface_muted),
                )
        });

        let open_table = move |_| table_target.set(Some(table_target_at(editable)));

        // "/" typed at a line's start: the blocks it can start.
        let slash_menu = slash_matches.map(|matches| {
            let (note, preedit) = (note.clone(), preedit.clone());
            SlashMenu {
                matches,
                on_pick: EventHandler::new(move |i: usize| {
                    let edit = {
                        let editor = editable.editor().peek();
                        let text = editor.rope().to_string();
                        let cursor = selection_of(&editor).1;
                        let Some((slash, _)) = markdown_edit::slash_query(&text, cursor) else {
                            return;
                        };
                        COMMANDS[i].edit(&text, slash, cursor)
                    };
                    end_undo_step(&note);
                    finish_composition(&preedit);
                    apply_edit(editable, &edit);
                    if COMMANDS[i].is_table() {
                        table_target.set(Some(table_target_at(editable)));
                    } else {
                        a11y_id.request_focus();
                    }
                }),
            }
        });
        let table_sheet = table_target.read().clone().map(|target| {
            let preedit = preedit.clone();
            let note = note.clone();
            TableSheet {
                table: target.table,
                existing: target.existing,
                on_done: EventHandler::new(move |table: Table| {
                    let edit = {
                        let editor = editable.editor().peek();
                        markdown_edit::write_table(&editor.rope().to_string(), target.at, &table)
                    };
                    end_undo_step(&note);
                    finish_composition(&preedit);
                    apply_edit(editable, &edit);
                    table_target.set(None);
                }),
                on_close: EventHandler::new(move |_| table_target.set(None)),
            }
        });

        let (can_undo, can_redo) = {
            let doc = note.doc.lock().unwrap();
            (doc.can_undo(), doc.can_redo())
        };
        let format_bar = FormatBar {
            open_table: EventHandler::new(open_table),
            editable,
            can_undo,
            can_redo,
            on_history: EventHandler::new({
                let (synced, note, preedit) = (synced.clone(), note.clone(), preedit.clone());
                move |undo: bool| {
                    undo_redo(editable, &synced, &note, &preedit, undo);
                    a11y_id.request_focus();
                }
            }),
            apply: EventHandler::new({
                let preedit = preedit.clone();
                let note = note.clone();
                move |edit: Edit| {
                    end_undo_step(&note);
                    finish_composition(&preedit);
                    apply_edit(editable, &edit);
                    a11y_id.request_focus();
                }
            }),
        };

        // Each line, or a table's card in place of its lines.
        let mut lines: Vec<Element> = Vec::with_capacity(line_count);
        let mut i = 0;
        while i < line_count {
            if let Some(block) = tables.iter().find(|b| b.start == i) {
                let block = block.clone();
                let rows = table_texts[i].clone();
                let at = table_starts[i];
                let mut heights = line_heights;
                lines.push(
                    rect()
                        .key(format!("table-{i}"))
                        .width(Size::fill())
                        .on_sized(move |e: Event<SizedEventData>| {
                            let mut heights = heights.write();
                            if heights.len() < block.end {
                                heights.resize(block.end, 0.);
                            }
                            heights[block.start] = e.area.height();
                            for h in &mut heights[block.start + 1..block.end] {
                                *h = HIDDEN;
                            }
                        })
                        .child(TableCard {
                            table: Table::parse(rows.iter().map(String::as_str)),
                            on_press: EventHandler::new(move |_| {
                                let table = {
                                    let editor = editable.editor().peek();
                                    markdown_edit::table_at(&editor.rope().to_string(), at)
                                };
                                if let Some(table) = table {
                                    table_target.set(Some(TableTarget {
                                        at,
                                        table,
                                        existing: true,
                                    }));
                                }
                            }),
                        })
                        .into_element(),
                );
                i = block.end;
                continue;
            }
            let style = styles.get_mut(i).map(std::mem::take);
            let (font_size, bold) = line_font(i, style.as_ref().map_or(Block::Plain, |s| s.block));
            let on_check =
                matches!(style.as_ref().map(|s| s.block), Some(Block::Task(_))).then(|| {
                    let preedit = preedit.clone();
                    let note = note.clone();
                    EventHandler::new(move |_| {
                        end_undo_step(&note);
                        let edit = {
                            let editor = editable.editor().peek();
                            let line_start = editor.char_to_utf16_cu(editor.line_to_char(i));
                            markdown_edit::toggle_task(
                                &editor.rope().to_string(),
                                line_start,
                                selection_of(&editor),
                            )
                        };
                        if let Some(edit) = edit {
                            finish_composition(&preedit);
                            apply_edit(editable, &edit);
                            haptics::play(Haptic::Click);
                        }
                    })
                });
            lines.push(
                ComposeLine {
                    line_index: i,
                    editable,
                    c,
                    is_focused,
                    touch,
                    heights: line_heights,
                    font_size,
                    bold,
                    markdown: style,
                    remote: marks.get_mut(i).map(std::mem::take).unwrap_or_default(),
                    on_check,
                }
                .into_element(),
            );
            i += 1;
        }

        let text_area = rect()
            .width(Size::fill())
            .height(Size::flex(1.))
            .a11y_id(a11y_id)
            .a11y_focusable(true)
            .a11y_role(AccessibilityRole::TextInput)
            // Shown by `use_composer_ime` (Android).
            .a11y_app_keyboard()
            .on_key_down(on_key_down)
            .on_key_up(on_key_up)
            .on_global_pointer_up(on_global_pointer_up)
            .on_pointer_down(move |_| {
                if focus.peek().is_focused() {
                    crate::utils::ime::reshow();
                }
                a11y_id.request_focus();
            })
            .on_touch_start(move |e: Event<TouchEventData>| {
                touch.touch_start(e.global_location, editable, || {
                    haptics::play(Haptic::HeavyClick)
                })
            })
            .on_touch_move(move |e: Event<TouchEventData>| touch.touch_move(e.global_location))
            .child(
                ScrollView::new_controlled(scroll)
                    .width(Size::fill())
                    .height(Size::fill())
                    .on_sized(move |e: Event<SizedEventData>| {
                        viewport.set_if_modified(e.area.height());
                    })
                    .child(
                        rect()
                            .vertical()
                            .width(Size::fill())
                            // Room to tap below the text, and to scroll it
                            // clear of the bottom edge.
                            .min_height(Size::px(240.))
                            .padding(Gaps::new(PAD, PAD, PAD * 4., PAD))
                            .maybe_child(placeholder)
                            .children(lines),
                    ),
            )
            .maybe_child(edit_menu);

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .child(text_area)
            .maybe_child(slash_menu)
            .child(format_bar)
            .maybe_child(table_sheet)
    }
}

/// Ctrl (⌘) + Z: undo (`Some(true)`); with Shift, or Ctrl + Y: redo.
fn history_shortcut(e: &KeyboardEventData) -> Option<bool> {
    if !(e.modifiers.ctrl() || e.modifiers.meta()) {
        return None;
    }
    match &e.key {
        Key::Character(ch) => match ch.to_lowercase().as_str() {
            "z" => Some(!e.modifiers.shift()),
            "y" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Ctrl (⌘) + B / I / U, and Tab / Shift+Tab between a table's cells.
fn shortcut_edit(editable: UseEditable, e: &KeyboardEventData) -> Option<Edit> {
    let command = e.modifiers.ctrl() || e.modifiers.meta();
    let editor = editable.editor().peek();
    let text = editor.rope().to_string();
    let selection = selection_of(&editor);
    match &e.key {
        Key::Character(ch) if command => {
            let kind = match ch.to_lowercase().as_str() {
                "b" => Inline::Bold,
                "i" => Inline::Italic,
                "u" => Inline::Underline,
                _ => return None,
            };
            Some(markdown_edit::toggle_inline(&text, selection, kind))
        }
        Key::Named(NamedKey::Tab) if !command => {
            markdown_edit::table_step(&text, selection.1, e.modifiers.shift())
        }
        _ => None,
    }
}
