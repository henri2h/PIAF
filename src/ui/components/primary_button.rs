use freya::prelude::*;

use crate::utils::const_values::AppColors;

/// The page's main action, full width (create, save): dimmed while `busy`.
pub fn primary_button(
    text: &str,
    busy: bool,
    mut on_press: impl FnMut() + 'static,
    c: AppColors,
) -> Element {
    rect()
        .width(Size::fill())
        .height(Size::px(52.))
        .corner_radius(26.)
        .background(c.primary)
        .center()
        .opacity(if busy { 0.6 } else { 1. })
        .on_press(move |_| on_press())
        .child(
            label()
                .text(text.to_string())
                .font_size(16.)
                .font_weight(FontWeight::MEDIUM)
                .color(c.on_primary),
        )
        .into_element()
}

/// Decline / Accept, side by side (an invitation, a follow request).
pub fn accept_decline(
    on_decline: EventHandler<()>,
    on_accept: EventHandler<()>,
    c: AppColors,
) -> Element {
    rect()
        .horizontal()
        .spacing(6.)
        .child(super::dialog_button(
            "Decline",
            None,
            c.on_surface_variant,
            on_decline,
        ))
        .child(super::dialog_button(
            "Accept",
            Some(c.primary),
            c.on_primary,
            on_accept,
        ))
        .into_element()
}
