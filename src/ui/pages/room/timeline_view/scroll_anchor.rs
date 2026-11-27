//! Positions in the message list measured from its end. The list is anchored
//! to the bottom, so these stay exact while history loads above, unlike
//! offsets from the top. Also remembers where each room was left.

use std::cell::RefCell;
use std::collections::HashMap;

/// Space under the last row (the list's bottom padding).
pub(in crate::ui::pages::room) const BOTTOM_PAD: f32 = 4.;

/// Distance from the end of the content to the top of row `idx`, from the
/// rows' measured `heights` (in list order); `None` while one from `idx`
/// on isn't measured yet.
pub(in crate::ui::pages::room) fn row_top_from_end(
    heights: &[Option<f32>],
    idx: usize,
) -> Option<f32> {
    heights
        .get(idx..)?
        .iter()
        .try_fold(BOTTOM_PAD, |acc, h| h.map(|h| acc + h))
}

/// The row at the top of a view whose top edge is `view_top` pixels above
/// the content's end: its index and how many of its pixels are hidden above
/// the edge. Unmeasured rows count as empty. An edge above every row (the
/// room's header in view) gives the first row, with a negative amount: the
/// gap above it.
pub(in crate::ui::pages::room) fn top_row(
    heights: &[Option<f32>],
    view_top: f32,
) -> Option<(usize, f32)> {
    let mut acc = BOTTOM_PAD;
    for (idx, h) in heights.iter().enumerate().rev() {
        acc += h.unwrap_or(0.);
        if acc >= view_top {
            return Some((idx, acc - view_top));
        }
    }
    (!heights.is_empty()).then_some((0, acc - view_top))
}

/// Where a room was left: the row at the top of the view and how many of
/// its pixels were hidden above it.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::ui::pages::room) struct Anchor {
    pub key: String,
    pub hidden: f32,
}

thread_local! {
    static LEFT_AT: RefCell<HashMap<String, Anchor>> = RefCell::new(HashMap::new());
}

/// Remembers where `room_id` is scrolled to, until the app quits; `None`
/// (at the end) forgets it.
pub(in crate::ui::pages::room) fn remember(room_id: &str, anchor: Option<Anchor>) {
    LEFT_AT.with(|m| {
        let mut m = m.borrow_mut();
        match anchor {
            Some(anchor) => {
                if m.get(room_id) != Some(&anchor) {
                    m.insert(room_id.to_string(), anchor);
                }
            }
            None => {
                m.remove(room_id);
            }
        }
    });
}

/// Where `room_id` was left, if not at its end.
pub(in crate::ui::pages::room) fn left_at(room_id: &str) -> Option<Anchor> {
    LEFT_AT.with(|m| m.borrow().get(room_id).cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_tops_add_up_from_the_end() {
        let heights = [Some(50.), Some(30.), Some(20.)];
        assert_eq!(row_top_from_end(&heights, 2), Some(BOTTOM_PAD + 20.));
        assert_eq!(row_top_from_end(&heights, 0), Some(BOTTOM_PAD + 100.));
        assert_eq!(row_top_from_end(&[Some(50.), None], 0), None);
        assert_eq!(row_top_from_end(&heights, 5), None);
    }

    #[test]
    fn finds_the_row_under_the_top_edge() {
        let heights = [Some(50.), Some(30.), Some(20.)];
        // Rows span 54..104, 24..54 and 4..24 above the end: an edge at 30
        // cuts the middle one, 24px of it above.
        assert_eq!(top_row(&heights, 30.), Some((1, 24.)));
        assert_eq!(top_row(&heights, 24.), Some((2, 0.)));
        // Above everything: the first row, that far below the edge.
        assert_eq!(top_row(&heights, 500.), Some((0, BOTTOM_PAD + 100. - 500.)));
        assert_eq!(top_row(&[], 500.), None);
    }

    #[test]
    fn forgets_a_room_left_at_its_end() {
        let anchor = Anchor {
            key: "$e".into(),
            hidden: 12.,
        };
        remember("!r", Some(anchor.clone()));
        assert_eq!(left_at("!r"), Some(anchor));
        remember("!r", None);
        assert_eq!(left_at("!r"), None);
    }
}
