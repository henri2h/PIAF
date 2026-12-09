use freya::prelude::{Color, ColorsSheet};

// ── AppColors — M3 color scheme, light and dark ───────────────────────────────

/// All M3 color tokens for the app. Use `use_app_colors()` inside components.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AppColors {
    // Brand
    pub primary: (u8, u8, u8),
    pub on_primary: (u8, u8, u8),
    /// Tonal blue for selected states (navigation indicator, …).
    pub primary_container: (u8, u8, u8),
    pub on_primary_container: (u8, u8, u8),
    // Surfaces
    pub surface: (u8, u8, u8),
    pub surface_container: (u8, u8, u8),
    pub surface_container_high: (u8, u8, u8),
    // Text
    pub on_surface: (u8, u8, u8),
    pub on_surface_variant: (u8, u8, u8),
    pub on_surface_muted: (u8, u8, u8),
    pub on_surface_faint: (u8, u8, u8),
    // Semantic
    pub error: (u8, u8, u8),
    // Borders
    pub outline: (u8, u8, u8),
    pub outline_variant: (u8, u8, u8),
    pub outline_variant_light: (u8, u8, u8),
    // Chat bubbles
    /// The user's own bubble: the accent in light themes, a dark accent tint
    /// in dark ones (a bright block of colour would dominate the screen).
    pub bubble_me_bg: (u8, u8, u8),
    pub bubble_me_text: (u8, u8, u8),
    pub bubble_other_text: (u8, u8, u8),
    // Reply quotes
    pub reply_me_bg: (u8, u8, u8),
    pub reply_other_bg: (u8, u8, u8),
    pub reply_me_sender: (u8, u8, u8),
    pub reply_other_sender: (u8, u8, u8),
    pub reply_me_text: (u8, u8, u8),
    pub reply_other_text: (u8, u8, u8),
    // Timestamps / receipts
    pub timestamp_me: (u8, u8, u8),
    pub receipt_default: (u8, u8, u8),
    pub receipt_read: (u8, u8, u8),
    // Reaction pills
    pub reaction_active_bg: (u8, u8, u8),
    pub reaction_active_text: (u8, u8, u8),
    pub reaction_default_bg: (u8, u8, u8),
    pub reaction_default_text: (u8, u8, u8),
    // Misc
    pub date_separator_bg: (u8, u8, u8),
    pub overflow_badge_bg: (u8, u8, u8),
    pub status_online: (u8, u8, u8),
    pub compose_text: (u8, u8, u8),
    pub compose_edit_text: (u8, u8, u8),
    pub splash_bg: (u8, u8, u8),
}

impl AppColors {
    /// Derive all app colors from freya's ColorsSheet.
    /// Standard tokens come directly from the sheet; chat-specific tokens are
    /// computed from the base colors, varying by light vs dark (detected via
    /// text_primary brightness).
    pub fn from_colors(c: &ColorsSheet) -> Self {
        let is_dark = c.text_primary.r() > 128;
        let rgb = |color: Color| (color.r(), color.g(), color.b());
        let (primary, background) = (rgb(c.primary), rgb(c.background));
        let (text, text_secondary) = (rgb(c.text_primary), rgb(c.text_secondary));
        let white = (255, 255, 255);

        // Chat colours come from the palette, so each theme gets bubbles in
        // its own accent: a tint of it under the user's own messages (a
        // solid block of accent would dominate the screen).
        let bubble = mix(primary, background, if is_dark { 0.27 } else { 0.16 });
        let bubble_me_bg = bubble;
        let bubble_me_text = text;
        let reply_me_bg = mix(primary, background, if is_dark { 0.42 } else { 0.28 });
        let reply_other_bg = rgb(c.surface_secondary);
        let reply_me_sender = if is_dark {
            mix(primary, white, 0.55)
        } else {
            primary
        };
        let reply_other_sender = primary;
        let reply_me_text = mix(text, bubble, 0.8);
        let reply_other_text = text_secondary;
        let timestamp_me = mix(text, bubble, 0.62);
        let on_primary_container = if is_dark {
            mix(primary, white, 0.35)
        } else {
            mix(primary, (0, 0, 0), 0.45)
        };
        let reaction_active_bg = rgb(c.focus);
        let reaction_active_text = on_primary_container;
        let reaction_default_text = text_secondary;
        let date_separator_bg = rgb(c.surface_secondary);

        Self {
            primary,
            on_primary: rgb(c.text_inverse),
            primary_container: rgb(c.focus),
            on_primary_container,
            surface: background,
            surface_container: rgb(c.surface_primary),
            surface_container_high: rgb(c.surface_secondary),
            on_surface: text,
            on_surface_variant: text_secondary,
            on_surface_muted: text_secondary,
            on_surface_faint: rgb(c.text_placeholder),
            error: rgb(c.error),
            outline: rgb(c.border),
            outline_variant: rgb(c.border_focus),
            outline_variant_light: rgb(c.border_disabled),
            bubble_me_bg,
            bubble_me_text,
            bubble_other_text: text,
            reply_me_bg,
            reply_other_bg,
            reply_me_sender,
            reply_other_sender,
            reply_me_text,
            reply_other_text,
            timestamp_me,
            receipt_default: timestamp_me,
            receipt_read: rgb(c.success),
            reaction_active_bg,
            reaction_active_text,
            reaction_default_bg: rgb(c.surface_primary),
            reaction_default_text,
            date_separator_bg,
            overflow_badge_bg: rgb(c.surface_inverse),
            status_online: rgb(c.success),
            compose_text: text,
            compose_edit_text: text_secondary,
            splash_bg: primary,
        }
    }
}

/// `a` weighted `t` (0 to 1) over `b`.
pub fn mix(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let m = |x: u8, y: u8| (x as f32 * t + y as f32 * (1. - t)).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

// ── Piaf color palettes for light and dark themes ─────────────────────────────

/// Light ("Ink"): the dark theme's periwinkle, deepened to read on a light page.
pub fn piaf_light_colors() -> ColorsSheet {
    ColorsSheet {
        primary: Color::from_rgb(61, 95, 217),
        secondary: Color::from_rgb(61, 95, 217),
        tertiary: Color::from_rgb(48, 78, 190),
        success: Color::from_rgb(56, 142, 60),
        warning: Color::from_rgb(230, 160, 0),
        error: Color::from_rgb(190, 40, 55),
        info: Color::from_rgb(61, 95, 217),
        background: Color::from_rgb(247, 248, 251),
        surface_primary: Color::from_rgb(238, 241, 247),
        surface_secondary: Color::from_rgb(228, 232, 241),
        surface_tertiary: Color::from_rgb(243, 245, 250),
        surface_inverse: Color::from_rgb(20, 24, 33),
        surface_inverse_secondary: Color::from_rgb(28, 32, 43),
        surface_inverse_tertiary: Color::from_rgb(36, 41, 54),
        border: Color::from_rgb(208, 214, 226),
        border_focus: Color::from_rgb(200, 207, 220),
        border_disabled: Color::from_rgb(226, 230, 238),
        text_primary: Color::from_rgb(22, 26, 36),
        text_secondary: Color::from_rgb(88, 98, 116),
        text_placeholder: Color::from_rgb(125, 134, 150),
        text_inverse: Color::WHITE,
        text_highlight: Color::from_rgb(61, 95, 217),
        focus: Color::from_rgb(219, 227, 255),
        active: Color::from_rgb(228, 232, 241),
        disabled: Color::from_rgb(208, 214, 226),
        overlay: Color::from_argb(128, 0, 0, 0),
        shadow: Color::from_argb(51, 0, 0, 0),
    }
}

/// Dark ("Ink"): a calm periwinkle accent on a blue-black page.
pub fn piaf_dark_colors() -> ColorsSheet {
    ColorsSheet {
        primary: Color::from_rgb(124, 156, 255),
        secondary: Color::from_rgb(124, 156, 255),
        tertiary: Color::from_rgb(100, 130, 230),
        success: Color::from_rgb(78, 175, 88),
        warning: Color::from_rgb(255, 213, 79),
        error: Color::from_rgb(239, 91, 107),
        info: Color::from_rgb(124, 156, 255),
        background: Color::from_rgb(14, 17, 22),
        surface_primary: Color::from_rgb(23, 27, 35),
        surface_secondary: Color::from_rgb(31, 36, 48),
        surface_tertiary: Color::from_rgb(20, 24, 33),
        surface_inverse: Color::from_rgb(232, 235, 242),
        surface_inverse_secondary: Color::from_rgb(220, 225, 234),
        surface_inverse_tertiary: Color::from_rgb(244, 246, 250),
        border: Color::from_rgb(44, 51, 64),
        border_focus: Color::from_rgb(38, 44, 56),
        border_disabled: Color::from_rgb(31, 37, 49),
        text_primary: Color::from_rgb(232, 235, 242),
        text_secondary: Color::from_rgb(151, 160, 176),
        text_placeholder: Color::from_rgb(112, 121, 136),
        text_inverse: Color::from_rgb(11, 16, 32),
        text_highlight: Color::from_rgb(124, 156, 255),
        focus: Color::from_rgb(34, 49, 90),
        active: Color::from_rgb(31, 36, 48),
        disabled: Color::from_rgb(44, 51, 64),
        overlay: Color::from_argb(51, 255, 255, 255),
        shadow: Color::from_argb(153, 0, 0, 0),
    }
}

/// Black ("OLED"): a true black page with a teal accent.
pub fn piaf_black_colors() -> ColorsSheet {
    ColorsSheet {
        primary: Color::from_rgb(63, 193, 176),
        secondary: Color::from_rgb(63, 193, 176),
        tertiary: Color::from_rgb(40, 160, 150),
        success: Color::from_rgb(78, 175, 88),
        warning: Color::from_rgb(255, 213, 79),
        error: Color::from_rgb(255, 95, 109),
        info: Color::from_rgb(63, 193, 176),
        background: Color::from_rgb(0, 0, 0),
        surface_primary: Color::from_rgb(18, 20, 23),
        surface_secondary: Color::from_rgb(27, 30, 34),
        surface_tertiary: Color::from_rgb(10, 11, 13),
        surface_inverse: Color::from_rgb(236, 239, 242),
        surface_inverse_secondary: Color::from_rgb(222, 226, 231),
        surface_inverse_tertiary: Color::from_rgb(246, 248, 250),
        border: Color::from_rgb(40, 44, 50),
        border_focus: Color::from_rgb(34, 38, 44),
        border_disabled: Color::from_rgb(26, 29, 33),
        text_primary: Color::from_rgb(236, 239, 242),
        text_secondary: Color::from_rgb(148, 155, 165),
        text_placeholder: Color::from_rgb(110, 117, 127),
        text_inverse: Color::from_rgb(0, 32, 28),
        text_highlight: Color::from_rgb(63, 193, 176),
        focus: Color::from_rgb(15, 56, 51),
        active: Color::from_rgb(27, 30, 34),
        disabled: Color::from_rgb(40, 44, 50),
        overlay: Color::from_argb(51, 255, 255, 255),
        shadow: Color::from_argb(153, 0, 0, 0),
    }
}
