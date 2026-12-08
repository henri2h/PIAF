use freya::prelude::*;
use freya::text_edit::*;
use freya_components::cursor_blink::use_cursor_blink;

use crate::ui::components::{RemoteMark, remote_carets};
use crate::utils::const_values::AppColors;
use crate::utils::markdown_edit::{self, Block, LineStyle};
use freya_core::elements::paragraph::ParagraphCursorExt;

/// A line's height, as a multiple of its font size (16 px: 24, the
/// composer's `LINE_H`).
const LINE_HEIGHT: f32 = 1.5;

/// One line of the composer (or a note): text, selection and blinking cursor.
#[derive(PartialEq)]
pub(crate) struct ComposeLine {
    pub line_index: usize,
    pub editable: UseEditable,
    pub c: AppColors,
    pub is_focused: bool,
    pub touch: TouchEdit,
    /// Measured height of each line (wrapped lines are taller), for the composer's height.
    pub heights: State<Vec<f32>>,
    /// 16 in the composer; a note's title line is larger.
    pub font_size: f32,
    pub bold: bool,
    /// Collaborators' carets and selections on this line (a shared note).
    pub remote: Vec<RemoteMark>,
    /// Markdown shown as typed (a note): styles, markers dimmed. `None`:
    /// plain text (the composer).
    pub markdown: Option<LineStyle>,
    /// A checklist item's box was tapped (a note): checks it. The tap
    /// doesn't move the cursor.
    pub on_check: Option<EventHandler<()>>,
}

/// The line's text as spans styled from its markdown. Only colours and
/// weights: the text, and so every position in it, is unchanged.
fn styled_spans(text: &str, style: &LineStyle, c: AppColors) -> Vec<Span<'static>> {
    let mut spans = Vec::with_capacity(style.runs.len() + 1);
    let mut end = 0;
    // A checklist's box reads as a control; a done item, as done.
    let task_box = markdown_edit::task_box(text).map_or(0, |b| b.end);
    let done = style.block == Block::Task(true);
    for run in &style.runs {
        let Some(piece) = text.get(run.range.clone()) else {
            continue;
        };
        end = run.range.end;
        let s = run.style;
        let in_box = run.range.start < task_box;
        let mut span = Span::new(piece.to_string()).color(if in_box {
            c.primary
        } else if s.marker || done {
            c.on_surface_faint
        } else if s.code {
            c.primary
        } else {
            c.compose_edit_text
        });
        if s.bold {
            span = span.font_weight(FontWeight::BOLD);
        }
        if s.italic {
            span = span.font_slant(FontSlant::Italic);
        }
        if s.code {
            span = span.font_family("monospace");
        }
        if in_box {
            span = span.font_weight(FontWeight::BOLD);
        }
        // Markers stay plain: a struck `~~` would read as a dash.
        if !s.marker {
            if s.strike || (done && !in_box) {
                span = span.text_decoration(TextDecoration::LineThrough);
            } else if s.underline {
                span = span.text_decoration(TextDecoration::Underline);
            }
        }
        spans.push(span);
    }
    if let Some(rest) = text.get(end..).filter(|r| !r.is_empty()) {
        let span = Span::new(rest.to_string());
        spans.push(if done {
            span.color(c.on_surface_faint)
                .text_decoration(TextDecoration::LineThrough)
        } else {
            span.color(c.compose_edit_text)
        });
    }
    spans
}

impl Component for ComposeLine {
    fn render_key(&self) -> DiffKey {
        (&self.line_index).into()
    }

    fn render(&self) -> impl IntoElement {
        let line_index = self.line_index;
        let mut editable = self.editable;
        let c = self.c;
        let touch = self.touch;
        let mut heights = self.heights;
        let holder = use_state(ParagraphHolder::default);

        let (text, is_active, cursor_index, highlights) = {
            let editor = editable.editor().read();
            // Without its newline: laid out, it would add an empty line
            // under the text, where a tap means "after the newline", i.e.
            // the start of the next line.
            let text = editor
                .line(line_index)
                .map(|l| {
                    let text = l.text.to_string();
                    let end = text.trim_end_matches(['\n', '\r']).len();
                    text[..end].to_string()
                })
                .unwrap_or_default();
            let is_active = editor.cursor_row() == line_index;
            // Only draw the cursor when this line is active AND the bar has focus.
            // This prevents the cursor from appearing under the placeholder text.
            let cursor_index = if is_active && self.is_focused {
                Some(editor.cursor_col())
            } else {
                None
            };
            let highlights = editor.get_visible_selection(EditorLine::Paragraph(line_index));
            (text, is_active, cursor_index, highlights)
        };

        // Blink when this line is active and the composer has keyboard focus.
        let (mut blink_timeout, cursor_color) = use_cursor_blink(
            is_active && self.is_focused,
            Color::from(c.compose_edit_text),
        );
        // Typing or moving the cursor keeps it solid; it only blinks once idle.
        use_side_effect_with_deps(&(text.clone(), cursor_index), move |_| {
            blink_timeout.reset();
        });

        let on_sized = move |e: Event<SizedEventData>| {
            let height = e.area.height();
            let known = heights.peek().get(line_index).copied();
            if known != Some(height) {
                let mut heights = heights.write();
                if heights.len() <= line_index {
                    heights.resize(line_index + 1, 0.);
                }
                heights[line_index] = height;
            }
        };

        // Pointer, not mouse: a tap places the cursor on touch screens too.
        let on_check = self.on_check.clone();
        let check_box = markdown_edit::task_box(&text);
        let on_pointer_down = move |e: Event<PointerEventData>| {
            if let (Some(on_check), Some(check_box)) = (&on_check, &check_box) {
                let index = {
                    let holder = holder.read();
                    let inner = holder.0.borrow();
                    inner.as_ref().map(|inner| {
                        let at = holder.visible_location(e.element_location());
                        inner
                            .paragraph
                            .cursor_index_at_point((at * inner.scale_factor).to_tuple())
                    })
                };
                if index.is_some_and(|i| i <= check_box.end) {
                    e.stop_propagation();
                    on_check.call(());
                    return;
                }
            }
            editable.process_event(EditableEvent::Down {
                location: e.element_location(),
                editor_line: EditorLine::Paragraph(line_index),
                holder: &holder.read(),
            });
        };

        let on_mouse_move = move |e: Event<MouseEventData>| {
            editable.process_event(EditableEvent::Move {
                location: e.element_location,
                editor_line: EditorLine::Paragraph(line_index),
                holder: &holder.read(),
            });
        };

        // After a long press, the selection follows the finger.
        let on_touch_move = move |e: Event<TouchEventData>| {
            touch.drag(
                editable,
                &holder.read(),
                EditorLine::Paragraph(line_index),
                e.element_location,
            );
        };

        let overlay = (!self.remote.is_empty()).then(|| {
            remote_carets(holder.read().clone(), text.clone(), self.remote.clone())
                .position(Position::new_absolute().top(0.).left(0.))
                .width(Size::percent(100.))
                .height(Size::percent(100.))
        });

        let line = paragraph()
            .holder(holder.read().clone())
            .on_touch_move(on_touch_move)
            .on_sized(on_sized)
            .on_pointer_down(on_pointer_down)
            .on_mouse_move(on_mouse_move)
            .cursor_index(cursor_index)
            .cursor_color(cursor_color)
            .highlights(highlights.map(|h| vec![h]))
            .width(Size::fill())
            // The space between lines is part of them: a tap anywhere on a
            // row reaches its text.
            .line_height(LINE_HEIGHT)
            .font_size(self.font_size)
            .font_weight(if self.bold {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            })
            .color(c.compose_edit_text);
        let line = match &self.markdown {
            Some(style) => line.spans_iter(styled_spans(&text, style, c).into_iter()),
            None => line.span(text),
        };

        // The overlay after the paragraph: it comes and goes without
        // remounting it.
        rect().width(Size::fill()).child(line).maybe_child(overlay)
    }
}
