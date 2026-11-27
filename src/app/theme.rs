use freya::prelude::*;

use crate::utils::const_values::{piaf_black_colors, piaf_dark_colors, piaf_light_colors};

/// The app's themes (Settings › Appearance).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeChoice {
    Light,
    /// "Ink": blue-black with a periwinkle accent.
    Dark,
    /// True black (OLED screens) with a teal accent.
    Black,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [Self::Light, Self::Dark, Self::Black];

    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::Black => "Black",
        }
    }

    /// The choice a theme was built from. Both dark ones are Freya's "dark"
    /// theme (components check that name); Black is told by its background.
    pub fn of(theme: &Theme) -> Self {
        if theme.name != "dark" {
            Self::Light
        } else if theme.colors.background == piaf_black_colors().background {
            Self::Black
        } else {
            Self::Dark
        }
    }

    /// Saved as `1` / `2` / `3`: `1` and `2` are what light and dark were
    /// saved as before Black.
    fn saved(self) -> &'static str {
        match self {
            Self::Light => "1",
            Self::Dark => "2",
            Self::Black => "3",
        }
    }
}

pub fn effective_theme(choice: ThemeChoice) -> Theme {
    let mut theme = match choice {
        ThemeChoice::Light => light_theme(),
        ThemeChoice::Dark | ThemeChoice::Black => dark_theme(),
    };
    theme.colors = match choice {
        ThemeChoice::Light => piaf_light_colors(),
        ThemeChoice::Dark => piaf_dark_colors(),
        ThemeChoice::Black => piaf_black_colors(),
    };
    theme
}

/// Theme preference file (next to the data directory).
fn pref_file() -> Option<std::path::PathBuf> {
    crate::utils::matrix::DATA_DIR
        .get()
        .and_then(|d| d.parent())
        .map(|p| p.join("theme_pref"))
}

/// The saved theme; light when nothing is saved.
pub fn load_choice() -> ThemeChoice {
    let saved = pref_file().and_then(|p| std::fs::read_to_string(p).ok());
    ThemeChoice::ALL
        .into_iter()
        .find(|c| saved.as_deref().map(str::trim) == Some(c.saved()))
        .unwrap_or(ThemeChoice::Light)
}

/// Applies a theme and remembers the choice.
pub fn set_theme(mut theme: State<Theme>, choice: ThemeChoice) {
    theme.set(effective_theme(choice));
    if let Some(path) = pref_file() {
        tokio::spawn(async move {
            let _ = tokio::fs::write(&path, choice.saved()).await;
        });
    }
}
