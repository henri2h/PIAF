use freya::prelude::*;

use super::switch_row::SwitchRow;
use crate::app::theme::ThemeChoice;
use crate::ui::components::Chip;
use crate::utils::use_app_colors;

#[derive(PartialEq)]
pub struct SettingsAppearance {}

impl Component for SettingsAppearance {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let theme = use_theme();
        let current = ThemeChoice::of(&theme.read());
        let swipe = super::swipe_settings::use_swipe_settings();
        // Touch only: desktop rows show hover buttons instead.
        let touch = cfg!(target_os = "android");

        let content = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(8., 0., 8., 0.))
            .child(super::section_label("Theme", c))
            .child(theme_selector(current, theme))
            .child(super::section_label("Messages", c))
            .child(SwitchRow::new(
                "Show link previews",
                crate::utils::url_preview::enabled(),
                crate::utils::url_preview::set_enabled,
            ))
            .maybe_child(touch.then(|| swipe.rows(c)));
        super::page("Appearance", content, c).maybe_child(swipe.sheet(c))
    }
}

fn theme_selector(current: ThemeChoice, theme: State<Theme>) -> Element {
    rect()
        .horizontal()
        .width(Size::fill())
        .content(Content::flex())
        .padding(Gaps::new(8., 16., 12., 16.))
        .spacing(8.)
        .children(ThemeChoice::ALL.into_iter().map(|choice| {
            Chip::new(choice.label(), choice == current, move |_| {
                crate::app::theme::set_theme(theme, choice);
            })
            .width(Size::flex(1.))
            .height(32.)
            .into_element()
        }))
        .into_element()
}
