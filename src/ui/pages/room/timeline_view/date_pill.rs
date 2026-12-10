use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use freya::prelude::*;
use matrix_sdk_ui::timeline::TimelineItem;

use super::scroll_anchor::{Anchor, remember, top_row};
use super::{AT_END_PX, FLOATING_LAYER, measured_heights, shown_items};
use crate::ui::components::use_fade;
use crate::utils::{format_date_key, format_date_label, use_app_colors};

/// The pill stays this long after the list stops moving.
const LINGER: Duration = Duration::from_millis(1200);

/// While the list scrolls, the day of the messages at its top, on a pill
/// under the app bar. Also remembers where a live room is scrolled to, for
/// when it is opened again. Its own component: it re-renders on every
/// scroll step.
#[derive(PartialEq)]
pub(in crate::ui::pages::room) struct DatePill {
    pub room_id: String,
    pub live: bool,
    pub scroll: ScrollController,
    pub viewport_height: State<f32>,
    pub messages: State<Vec<Arc<TimelineItem>>>,
    pub heights: State<HashMap<String, f32>>,
}

impl Component for DatePill {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        // Subscribes to the scroll position.
        let _: (f64, f64) = self.scroll.into();
        let distance = self.scroll.distance_from_end() as f32;
        let viewport = *self.viewport_height.read();

        let mut moving = use_state(|| false);
        let generation = use_hook(|| Rc::new(Cell::new(0u64)));
        let mounted = use_hook(|| Rc::new(Cell::new(false)));
        // By the distance from the end: history loading above, or a message
        // arriving while at the end, isn't the user scrolling.
        use_side_effect_with_deps(&(distance.round() as i64), move |_| {
            if !mounted.replace(true) {
                return;
            }
            let ticket = generation.get() + 1;
            generation.set(ticket);
            if !*moving.peek() {
                moving.set(true);
            }
            let generation = generation.clone();
            spawn(async move {
                timer(LINGER).await;
                if generation.get() == ticket {
                    moving.set(false);
                }
            });
        });
        let opacity = use_fade(*moving.read(), 200);

        let msgs = self.messages.read();
        let shown = shown_items(&msgs);
        let heights = measured_heights(shown, &self.heights.peek());
        let top = top_row(&heights, distance + viewport);

        if self.live {
            let anchor = top
                .filter(|_| distance >= AT_END_PX)
                .map(|(idx, hidden)| Anchor {
                    key: super::row_key(&shown[idx]),
                    hidden,
                });
            remember(&self.room_id, anchor);
        }

        let day = top.and_then(|(idx, _)| {
            shown[idx..]
                .iter()
                .find_map(|item| item.as_event())
                .map(|event| format_date_label(&format_date_key(event.timestamp())))
        });
        let (Some(day), true) = (day, opacity > 0.) else {
            return rect().into_element();
        };
        rect()
            .position(Position::new_absolute().top(8.).left(0.))
            .width(Size::percent(100.))
            .layer(FLOATING_LAYER)
            .horizontal()
            .main_align(Alignment::Center)
            .opacity(opacity)
            .child(
                rect()
                    .padding(Gaps::new(4., 12., 4., 12.))
                    .corner_radius(12.)
                    .background(c.date_separator_bg)
                    .shadow(Shadow::new().y(1.).blur(4.).color((0, 0, 0, 50)))
                    .child(label().text(day).font_size(12.).color(c.on_surface)),
            )
            .into_element()
    }
}
