//! A note read as rendered markdown (the app bar's eye button). Checklist
//! items are drawn here, not by the markdown viewer: a tap on one checks it
//! in the note.

use freya::prelude::*;

use crate::utils::markdown_edit::{self, Block};
use crate::utils::notes::doc::TextChange;
use crate::utils::notes::engine::OpenNote;
use crate::utils::{use_app_colors, use_watch_tick};

/// Indent of a nested item, per leading space.
const INDENT_PER_SPACE: f32 = 10.;

#[derive(PartialEq)]
pub(super) struct NotePreview {
    pub note: OpenNote,
    /// A viewer's: the checkboxes don't toggle.
    pub read_only: bool,
}

/// A run of the body's lines: markdown, or a checklist item.
enum Part {
    Markdown(String),
    /// Its line's start in the whole text (UTF-16), indent, checked, text.
    Task {
        line_start: usize,
        indent: usize,
        checked: bool,
        text: String,
    },
}

/// The body (the text after its title line) cut around checklist items.
/// `offset`: where the body starts in the text (UTF-16).
fn parts(body: &str, offset: usize) -> Vec<Part> {
    let lines: Vec<&str> = body.split('\n').collect();
    let styles = markdown_edit::style_lines(lines.iter().copied());
    let mut parts = Vec::new();
    let mut markdown = String::new();
    let mut at = offset;
    for (line, style) in lines.iter().zip(styles) {
        match (style.block, markdown_edit::task_box(line)) {
            (Block::Task(checked), Some(task_box)) => {
                if !markdown.trim().is_empty() {
                    parts.push(Part::Markdown(std::mem::take(&mut markdown)));
                }
                markdown.clear();
                parts.push(Part::Task {
                    line_start: at,
                    indent: line.len() - line.trim_start().len(),
                    checked,
                    text: line[task_box.end..].trim().to_string(),
                });
            }
            _ => {
                markdown.push_str(line);
                markdown.push('\n');
            }
        }
        at += line.encode_utf16().count() + 1;
    }
    if !markdown.trim().is_empty() {
        parts.push(Part::Markdown(markdown));
    }
    parts
}

/// Checks or unchecks the item on the line starting at `line_start`.
fn toggle(note: &OpenNote, line_start: usize) {
    let mut doc = note.doc.lock().unwrap();
    let Some(edit) = markdown_edit::toggle_task(&doc.text(), line_start, (0, 0)) else {
        return;
    };
    doc.end_undo_step();
    let change = TextChange {
        start: edit.start,
        removed: edit.removed,
        inserted: edit.inserted,
    };
    if let Some(update) = doc.edit(&change) {
        note.local(update);
    }
}

impl Component for NotePreview {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        // Re-renders when a collaborator changes it, and on our own taps.
        let _ = use_watch_tick(&self.note.remote).read();
        let mut toggled = use_state(|| 0u64);
        let _ = toggled.read();
        let text = self.note.doc.lock().unwrap().text();
        // The first line is the title, as in the editor (not a paragraph).
        let (title, rest) = text.split_once('\n').unwrap_or((&text, ""));
        let rest_offset = title.encode_utf16().count() + 1;
        let title = title.trim_start_matches('#').trim();
        let markdown = |text: String| {
            MarkdownViewer::new(text)
                .color(c.on_surface)
                .color_link(c.primary)
                .into_element()
        };
        let body = if text.trim().is_empty() {
            label()
                .text("Nothing written yet")
                .font_size(16.)
                .color(c.on_surface_muted)
                .into_element()
        } else {
            let items = parts(rest, rest_offset).into_iter().map(|part| match part {
                Part::Markdown(text) => markdown(text),
                Part::Task {
                    line_start,
                    indent,
                    checked,
                    text,
                } => {
                    let note = self.note.clone();
                    let read_only = self.read_only;
                    let text = if checked && !text.is_empty() {
                        format!("~~{text}~~")
                    } else {
                        text
                    };
                    rect()
                        .key(line_start)
                        .horizontal()
                        .width(Size::fill())
                        .content(Content::Flex)
                        .cross_align(Alignment::Start)
                        .spacing(10.)
                        .padding(Gaps::new(0., 0., 0., indent as f32 * INDENT_PER_SPACE))
                        .child(
                            rect()
                                .padding(Gaps::new(1., 0., 0., 0.))
                                .on_press(move |_| {
                                    if read_only {
                                        return;
                                    }
                                    toggle(&note, line_start);
                                    crate::utils::haptics::play(
                                        crate::utils::haptics::Haptic::Click,
                                    );
                                    *toggled.write() += 1;
                                })
                                .child(
                                    SvgViewer::new(if checked {
                                        freya_icons::lucide::square_check()
                                    } else {
                                        freya_icons::lucide::square()
                                    })
                                    .width(Size::px(22.))
                                    .height(Size::px(22.))
                                    .color(if checked {
                                        c.primary
                                    } else {
                                        c.on_surface_variant
                                    }),
                                ),
                        )
                        .child(
                            rect().width(Size::flex(1.)).child(
                                MarkdownViewer::new(text)
                                    .color(if checked {
                                        c.on_surface_muted
                                    } else {
                                        c.on_surface
                                    })
                                    .color_link(c.primary),
                            ),
                        )
                        .into_element()
                }
            });
            rect()
                .vertical()
                .width(Size::fill())
                .spacing(12.)
                .maybe_child((!title.is_empty()).then(|| {
                    label()
                        .text(title.to_string())
                        .font_size(24.)
                        .font_weight(FontWeight::BOLD)
                        .color(c.on_surface)
                }))
                .children(items)
                .into_element()
        };
        ScrollView::new()
            .width(Size::fill())
            .height(Size::fill())
            .child(
                rect()
                    .width(Size::fill())
                    .padding(Gaps::new(20., 20., 80., 20.))
                    .child(body),
            )
    }
}
