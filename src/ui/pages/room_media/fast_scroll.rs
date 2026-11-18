use freya::prelude::*;

use crate::ui::components::use_fade;
use crate::utils::use_app_colors;

const HANDLE_H: f32 = 48.;
const STRIP_W: f32 = 28.;

/// Fast-scroll handle on the right edge with a bubble showing the date of the
/// top row. Shown while the grid scrolls; dragging the handle scrolls.
#[derive(Clone)]
pub(super) struct FastScroll {
    pub label: String,
    /// The grid is scrolling.
    pub visible: bool,
    /// Where the grid is scrolled, 0 to 1.
    pub fraction: f32,
    pub viewport_height: f32,
    /// The handle was dragged to this fraction.
    pub on_drag: EventHandler<f32>,
}

impl PartialEq for FastScroll {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label
            && self.visible == other.visible
            && self.fraction == other.fraction
            && self.viewport_height == other.viewport_height
    }
}

impl Component for FastScroll {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut dragging = use_state(|| false);
        // Window y of the strip's top, taken when a drag starts.
        let mut origin = use_state(|| 0f32);
        let opacity = use_fade(self.visible || *dragging.read(), 200);
        if opacity <= 0. {
            return rect().into_element();
        }
        let track = (self.viewport_height - HANDLE_H).max(1.);
        let top = self.fraction.clamp(0., 1.) * track;
        let on_drag = self.on_drag.clone();
        let drag_to = move |window_y: f32| {
            on_drag.call(((window_y - origin() - HANDLE_H / 2.) / track).clamp(0., 1.));
        };
        let (down, moved) = (drag_to.clone(), drag_to);

        rect()
            .position(Position::new_absolute().top(0.).right(0.))
            .layer(1000)
            .width(Size::px(STRIP_W))
            .height(Size::percent(100.))
            .opacity(opacity)
            .on_pointer_down(move |e: Event<PointerEventData>| {
                e.stop_propagation();
                let (global, local) = (e.global_location().y as f32, e.element_location().y as f32);
                origin.set(global - local);
                dragging.set(true);
                down(global);
            })
            .on_global_pointer_move(move |e: Event<PointerEventData>| {
                if *dragging.peek() {
                    moved(e.global_location().y as f32);
                }
            })
            .on_global_pointer_up(move |_| {
                if *dragging.peek() {
                    dragging.set(false);
                }
            })
            .child(
                rect()
                    .position(Position::new_absolute().top(top).right(3.))
                    .width(Size::px(6.))
                    .height(Size::px(HANDLE_H))
                    .corner_radius(3.)
                    .background(c.on_surface_variant),
            )
            .child(
                rect()
                    .position(
                        Position::new_absolute()
                            .top(top + (HANDLE_H - 30.) / 2.)
                            .right(STRIP_W + 2.),
                    )
                    .height(Size::px(30.))
                    .center()
                    .padding(Gaps::new(0., 12., 0., 12.))
                    .corner_radius(15.)
                    .background(c.on_surface)
                    .interactive(false)
                    .child(
                        label()
                            .text(self.label.clone())
                            .font_size(13.)
                            .font_weight(FontWeight::MEDIUM)
                            .color(c.surface)
                            .max_lines(1),
                    ),
            )
            .into_element()
    }
}
