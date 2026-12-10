//! The text area's height (a long line wraps over several rows) and keeping
//! the cursor in view past `MAX_LINES`.

use freya::prelude::*;
use freya::text_edit::*;

pub(super) const LINE_H: f32 = 24.;
const MAX_LINES: usize = 5;
/// Above and below the text: one line makes a 48px pill.
pub(super) const V_PAD: f32 = 12.;

pub(super) struct ComposerHeight {
    pub line_count: usize,
    /// The text area's content height, capped at `MAX_LINES`.
    pub inner_h: f32,
    pub is_empty: bool,
}

fn row_height(heights: &[f32], i: usize) -> f32 {
    heights
        .get(i)
        .copied()
        .filter(|h| *h > 0.)
        .unwrap_or(LINE_H)
}

pub(super) fn use_composer_height(
    editable: UseEditable,
    line_heights: State<Vec<f32>>,
    scroll: ScrollController,
) -> ComposerHeight {
    let line_count = editable.editor().read().len_lines().max(1);
    let content_h: f32 = (0..line_count)
        .map(|i| row_height(&line_heights.read(), i))
        .sum();
    let inner_h = content_h.min(MAX_LINES as f32 * LINE_H);
    let is_empty = editable.editor().read().rope().len_chars() == 0;
    use_side_effect(move || {
        let editor = editable.editor().read();
        let heights = line_heights.read();
        let row = editor.cursor_row();
        let row_len = editor.line(row).map(|l| l.utf16_len()).unwrap_or(0);
        let fraction = if row_len == 0 {
            0.
        } else {
            editor.cursor_col() as f32 / row_len as f32
        };
        let content: f32 = (0..editor.len_lines().max(1))
            .map(|i| row_height(&heights, i))
            .sum();
        let viewport = content.min(MAX_LINES as f32 * LINE_H);
        // The cursor's row inside a wrapped line, estimated from its column.
        let line_top: f32 = (0..row).map(|i| row_height(&heights, i)).sum();
        let top = line_top + fraction * (row_height(&heights, row) - LINE_H).max(0.);
        scroll_cursor_into_view(scroll, top, top + LINE_H, content, viewport);
    });
    ComposerHeight {
        line_count,
        inner_h,
        is_empty,
    }
}

/// Scrolls just enough for the cursor row `top..bottom` (content coordinates,
/// below the top padding) to be visible in a `viewport` tall text area.
/// Converges: the effect calling it re-runs on every scroll write (measured
/// rows can be shorter than `LINE_H`, which used to make it oscillate forever).
fn scroll_cursor_into_view(
    mut scroll: ScrollController,
    top: f32,
    bottom: f32,
    content: f32,
    viewport: f32,
) {
    let (_, y) = Into::<(f64, f64)>::into(scroll);
    let view_top = y as f32;
    // A row taller than the viewport shows its top.
    let bottom = bottom.min(top + viewport);
    let target = if top < view_top {
        top
    } else if bottom > view_top + viewport {
        bottom - viewport
    } else {
        view_top
    };
    let target = f64::from(target.clamp(0., (content - viewport).max(0.)));
    if (target - y).abs() > 0.5 {
        scroll.scroll_to_y(target);
    }
}
