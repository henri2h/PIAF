//! Room row gestures. Both platforms expose the same API:
//! `use_row_interaction()`, `is_highlighted()`, `allows_press()`, `feedback()`, `attach()`.

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod desktop;

use freya::prelude::Gaps;

/// Around a row's card (its highlight), inside the row.
pub(super) fn card_inset() -> Gaps {
    Gaps::new(2., 8., 2., 8.)
}

/// Opens the row's context menu; `true` when triggered by a pointer down.
pub type OnMenu = std::rc::Rc<dyn Fn(bool)>;

#[cfg(target_os = "android")]
pub use android::use_row_interaction;
#[cfg(not(target_os = "android"))]
pub use desktop::use_row_interaction;
