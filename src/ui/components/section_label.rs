use freya::prelude::*;

use crate::utils::const_values::AppColors;

/// A section's heading: small, medium weight, in the primary colour. The
/// caller adds the padding around it.
pub fn section_label(text: impl Into<String>, c: AppColors) -> Label {
    label()
        .text(text.into())
        .font_size(12.)
        .font_weight(FontWeight::MEDIUM)
        .color(c.primary)
}
