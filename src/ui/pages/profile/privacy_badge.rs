use freya::prelude::*;

use crate::utils::const_values::AppColors;
use crate::utils::social::profile::Privacy;

/// "Public", "Private" or "Private · End-to-end encrypted", with its icon.
pub(super) fn privacy_badge(privacy: Privacy, c: AppColors) -> Element {
    let icon = match privacy {
        Privacy::Public => freya_icons::lucide::globe(),
        _ => freya_icons::lucide::lock(),
    };
    rect()
        .horizontal()
        .cross_align(Alignment::Center)
        .spacing(6.)
        .padding(Gaps::new(4., 10., 4., 8.))
        .corner_radius(12.)
        .background(c.surface_container_high)
        .child(
            SvgViewer::new(icon)
                .width(Size::px(14.))
                .height(Size::px(14.))
                .color(c.on_surface_variant),
        )
        .child(
            label()
                .text(privacy.label())
                .font_size(12.)
                .font_weight(FontWeight::MEDIUM)
                .color(c.on_surface_variant),
        )
        .into_element()
}
