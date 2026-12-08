use freya::prelude::*;

use super::FLOATING_LAYER;
use crate::ui::components::IconButton;
use crate::utils::use_app_colors;

const BUTTON: f32 = 44.;

/// After a jump to a message (a tapped reply, a search result), a round
/// button over the timeline's corner that goes back to where the user was.
/// `return_to`: that place, as a distance from the end (it survives history
/// loading above). Gone once used, or once the user scrolls back there.
#[derive(PartialEq)]
pub(in crate::ui::pages::room) struct ReturnButton {
    pub scroll: ScrollController,
    pub return_to: State<Option<f32>>,
    pub viewport_height: State<f32>,
}

impl Component for ReturnButton {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut scroll = self.scroll;
        let mut return_to = self.return_to;
        let _: (f64, f64) = scroll.into();
        let distance = scroll.distance_from_end() as f32;
        let viewport = *self.viewport_height.read();
        let target = *return_to.read();

        // Scrolled back there by hand: nothing to return to.
        let back = target.is_some_and(|target| (distance - target).abs() < viewport / 3.);
        use_side_effect_with_deps(&back, move |back| {
            if *back && return_to.peek().is_some() {
                return_to.set(None);
            }
        });
        let Some(target) = target.filter(|_| !back) else {
            return rect().into_element();
        };

        // Above "Jump to latest" while it shows (past half a screen).
        let bottom = if distance > viewport / 2. {
            12. + BUTTON + 12.
        } else {
            12.
        };
        rect()
            .position(Position::new_absolute().bottom(bottom).right(12.))
            .layer(FLOATING_LAYER)
            .corner_radius(BUTTON / 2.)
            .shadow(Shadow::new().y(2.).blur(6.).color((0, 0, 0, 60)))
            .child(
                IconButton::new(freya_icons::lucide::undo_2(), c.on_surface, move |_| {
                    scroll.scroll_to_distance_from_end(f64::from(target), true);
                    return_to.set(None);
                })
                .tooltip("Back to where you were")
                .background(c.surface_container_high)
                .size(BUTTON, 22.),
            )
            .into_element()
    }
}
