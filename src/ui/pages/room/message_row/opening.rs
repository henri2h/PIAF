//! Spinners shown while a tapped attachment is fetched.

use freya::prelude::*;

use crate::utils::media;

/// A round icon; a spinner replaces it while `key`'s media is being fetched.
#[derive(PartialEq)]
pub struct OpeningIcon {
    pub key: String,
    pub icon: Bytes,
    pub color: Color,
    pub size: f32,
}

impl Component for OpeningIcon {
    fn render(&self) -> impl IntoElement {
        let opening = media::use_opening(&self.key);
        if opening {
            CircularLoader::new().size(self.size).into_element()
        } else {
            SvgViewer::new(self.icon.clone())
                .color(self.color)
                .width(Size::px(self.size))
                .height(Size::px(self.size))
                .into_element()
        }
    }
}
