use freya::prelude::*;

use crate::ui::components::ListItem;
use crate::utils::prefs::BoolPref;

/// A settings row with a switch. `on_change` gets each new value the user
/// sets; a new `value` from the caller (a reload) moves the switch.
pub(crate) struct SwitchRow {
    pub title: &'static str,
    pub supporting: Option<&'static str>,
    pub value: bool,
    pub on_change: EventHandler<bool>,
}

impl SwitchRow {
    pub fn new(title: &'static str, value: bool, on_change: impl FnMut(bool) + 'static) -> Self {
        Self {
            title,
            supporting: None,
            value,
            on_change: EventHandler::new(on_change),
        }
    }

    /// A row for an app-wide preference.
    pub fn pref(title: &'static str, pref: &'static BoolPref) -> Self {
        Self::new(title, pref.get(), move |on| pref.set(on))
    }

    pub fn supporting(mut self, text: &'static str) -> Self {
        self.supporting = Some(text);
        self
    }
}

impl PartialEq for SwitchRow {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title
            && self.supporting == other.supporting
            && self.value == other.value
    }
}

impl Component for SwitchRow {
    fn render(&self) -> impl IntoElement {
        let value = self.value;
        let mut on = use_state(|| value);
        // The last value known on both sides: a change from neither is the user's.
        let mut known = use_state(|| value);
        use_side_effect_with_deps(&value, move |value| {
            known.set(*value);
            on.set(*value);
        });
        let on_change = self.on_change.clone();
        use_side_effect(move || {
            let now = *on.read();
            if now != *known.peek() {
                known.set(now);
                on_change.call(now);
            }
        });

        let c = crate::utils::use_app_colors();
        let color = |rgb: (u8, u8, u8)| Some(Preference::Specific(Color::from(rgb)));
        // Freya's default draws the "on" thumb in the track's colour here.
        let switch = Switch::new(on).theme_colors(SwitchColorsThemePartial {
            background: color(c.surface_container_high),
            thumb_background: color(c.outline),
            toggled_background: color(c.primary),
            toggled_thumb_background: color(c.on_primary),
            ..Default::default()
        });
        let mut item = ListItem::new(self.title).trailing(switch);
        if let Some(text) = self.supporting {
            item = item.supporting(text);
        }
        item
    }
}
