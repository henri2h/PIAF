use freya::prelude::*;

use crate::utils::const_values::AppColors;

/// A bottom sheet on Android, a `Popup` elsewhere; the optional title heads
/// either. `on_close` runs on a backdrop press or Esc.
pub fn adaptive_sheet(
    c: AppColors,
    title: Option<&str>,
    on_close: impl FnMut() + 'static,
    body: impl IntoIterator<Item = Element>,
) -> Element {
    #[cfg(target_os = "android")]
    {
        let mut sheet = super::bottom_sheet(c, on_close);
        if let Some(title) = title {
            sheet = sheet.title(title);
        }
        sheet.children(body).into_element()
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = c;
        let mut on_close = on_close;
        Popup::new()
            .on_close_request(move |_| on_close())
            .maybe_child(title.map(|t| PopupTitle::new(t.to_string())))
            .children(body)
            .into_element()
    }
}
