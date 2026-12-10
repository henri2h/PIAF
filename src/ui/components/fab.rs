//! Material floating action button, bottom right of its parent: a page's
//! main creation action (new chat, new note).

use bytes::Bytes;
use freya::prelude::*;

use super::HoverableExt;
use crate::utils::const_values::AppColors;

/// Room a list leaves at its end so its last row scrolls clear of the button.
pub const FAB_CLEARANCE: f32 = 56. + 16. + 8.;

/// `shown`: 0 (hidden below the edge) to 1 (in place). `busy`: a spinner
/// replaces the icon while the action runs (presses still reach `on_press`,
/// which ignores them).
pub fn fab(
    icon: Bytes,
    tooltip: &'static str,
    c: AppColors,
    shown: f32,
    busy: bool,
    mut on_press: impl FnMut() + 'static,
) -> Element {
    let content = if busy {
        CircularLoader::new().size(24.).into_element()
    } else {
        SvgViewer::new(icon)
            .color(c.on_primary_container)
            .width(Size::px(24.))
            .height(Size::px(24.))
            .into_element()
    };
    rect()
        .position(Position::new_absolute().bottom(16.).right(16.))
        .offset_y((1. - shown) * 88.)
        .opacity(shown)
        // Layers grow by one per nesting level, so the list rows sit far above
        // `layer(1)`. Jump well past them, but stay below overlays (popups, menus).
        .layer(1000)
        .corner_radius(16.)
        .shadow(Shadow::new().y(3.).blur(8.).color((0, 0, 0, 60)))
        .child(
            TooltipContainer::new(Tooltip::new_text(tooltip))
                .position(AttachedPosition::Top)
                .child(
                    rect()
                        .center()
                        .width(Size::px(56.))
                        .height(Size::px(56.))
                        .corner_radius(16.)
                        .background(c.primary_container)
                        // Solid nodes only block hover for events they listen to: without
                        // this, rows (`on_pointer_over`) underneath light up too.
                        .on_pointer_over(|_| {})
                        .on_press(move |_| on_press())
                        .child(content)
                        .hoverable(Size::px(56.), Size::px(56.), 16.),
                ),
        )
        .into_element()
}
