use std::collections::HashMap;

use freya::prelude::*;

use super::message_row::MessageRow;
use super::timeline_view::AT_END_PX;
use crate::utils::use_app_colors;

/// One measured row of the timeline. A component, so a timeline update
/// rebuilds only the rows whose props changed.
#[derive(PartialEq)]
pub(super) struct TimelineRow {
    pub row_key: String,
    pub highlighted: bool,
    pub heights: State<HashMap<String, f32>>,
    /// Set on a row that just arrived at the end of the list: its height,
    /// once measured, is added to the scroll's distance from the end, so a
    /// view scrolled up keeps showing the same messages.
    pub follow: Option<ScrollController>,
    pub row: MessageRow,
}

impl Component for TimelineRow {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let key = self.row_key.clone();
        let mut heights = self.heights;
        let follow = self.follow;
        rect()
            .width(Size::fill())
            .maybe(self.highlighted, |r| r.background(c.primary_container))
            .on_sized(move |e: Event<SizedEventData>| {
                let h = e.area.height();
                let previous = heights.peek().get(&key).copied();
                if previous != Some(h) {
                    if let (None, Some(mut scroll)) = (previous, follow) {
                        scroll.content_added_at_end(f64::from(h), f64::from(AT_END_PX));
                    }
                    heights.write().insert(key.clone(), h);
                }
            })
            .child(self.row.clone())
    }
}
