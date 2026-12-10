use freya::prelude::*;

use crate::ui::components::use_fade;
use crate::utils::use_app_colors;

/// "Loading older media…" pinned over the bottom of a list while history loads.
/// An overlay: it never moves the content under it.
#[derive(PartialEq)]
pub(super) struct LoadingBanner {
    pub active: bool,
}

impl Component for LoadingBanner {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let opacity = use_fade(self.active, 180);
        if opacity <= 0. {
            return rect().into_element();
        }
        rect()
            .position(Position::new_absolute().bottom(8.).left(0.))
            // Over the scroll view, which raises its content.
            .layer(1000)
            .width(Size::percent(100.))
            .center()
            .opacity(opacity)
            .interactive(false)
            .child(
                rect()
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(8.)
                    .padding(Gaps::new(6., 14., 6., 12.))
                    .corner_radius(16.)
                    .background(c.surface_container_high)
                    .child(CircularLoader::new().size(14.))
                    .child(
                        label()
                            .text("Loading older media…")
                            .font_size(13.)
                            .color(c.on_surface),
                    ),
            )
            .into_element()
    }
}
