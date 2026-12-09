use std::sync::Arc;

use freya::prelude::*;

use crate::Route;
use crate::ui::components::{ListItem, TopAppBar, confirm_dialog};
use crate::utils::const_values::AppColors;
use crate::utils::use_app_colors;

mod about;
mod account;
mod advanced;
mod appearance;
mod notification_rules;
mod notifications;
mod privacy;
mod profile;
mod security;
mod switch_row;
pub(crate) use switch_row::SwitchRow;

pub use about::SettingsAbout;
pub use account::SettingsAccount;
pub use advanced::SettingsAdvanced;
pub use appearance::SettingsAppearance;
pub use notifications::SettingsNotifications;
pub use privacy::SettingsPrivacy;
pub use profile::SettingsProfile;
pub use security::SettingsSecurity;

thread_local! {
    static LAST_ENCRYPTION: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

#[derive(PartialEq)]
pub struct Settings {}

impl Component for Settings {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();

        let theme_label = crate::app::theme::ThemeChoice::of(&use_theme().read()).label();

        let user_id = crate::utils::matrix::my_user_id().unwrap_or_default();
        let mut confirm_sign_out = use_state(|| false);
        let signing_out = use_state(|| false);
        let is_signing_out = *signing_out.read();
        // "Verified" / "Not verified" / "Recovery not set up" under Encryption:
        // the last one known while it loads, so the rows below don't shift.
        let mut encryption: State<&'static str> =
            use_state(|| LAST_ENCRYPTION.with(|l| l.get()).unwrap_or("Checking…"));
        use_hook(move || {
            let load = move || {
                spawn(async move {
                    if let Some(Ok(s)) =
                        crate::utils::on_tokio(crate::utils::recovery::status()).await
                    {
                        let summary = security::summary(&s);
                        LAST_ENCRYPTION.with(|l| l.set(Some(summary)));
                        encryption.set(summary);
                    }
                });
            };
            load();
            crate::utils::bridge_watch(&crate::utils::recovery::changes(), move |_| load());
        });
        let encryption_line = *encryption.read();

        rect()
            .expanded()
            .vertical()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new("Settings"))
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::flex(1.0))
                    .child(
                        rect()
                            .vertical()
                            .width(Size::fill())
                            .padding(Gaps::new(8., 0., 8., 0.))
                            .child(section_label("Account", c))
                            .child(nav_row(
                                "Profile",
                                Some(user_id.as_str()),
                                freya_icons::lucide::user(),
                                c,
                                Arc::new(|| {
                                    crate::app::navigation::push(Route::SettingsProfile);
                                }),
                            ))
                            .child(nav_row(
                                "Account",
                                Some("Password, email, deactivation"),
                                freya_icons::lucide::key_round(),
                                c,
                                Arc::new(|| {
                                    crate::app::navigation::push(Route::SettingsAccount);
                                }),
                            ))
                            .child(section_label("Privacy & Security", c))
                            .child(nav_row(
                                "Encryption & Sessions",
                                Some(encryption_line),
                                freya_icons::lucide::shield(),
                                c,
                                Arc::new(|| {
                                    crate::app::navigation::push(Route::SettingsSecurity);
                                }),
                            ))
                            .child(nav_row(
                                "Privacy",
                                Some("Read receipts, typing, ignored users"),
                                freya_icons::lucide::eye_off(),
                                c,
                                Arc::new(|| {
                                    crate::app::navigation::push(Route::SettingsPrivacy);
                                }),
                            ))
                            .child(section_label("System", c))
                            .child(nav_row(
                                "Notifications",
                                Some("Chats, mentions, keywords"),
                                freya_icons::lucide::bell(),
                                c,
                                Arc::new(|| {
                                    crate::app::navigation::push(Route::SettingsNotifications);
                                }),
                            ))
                            .child(section_label("Appearance", c))
                            .child(nav_row(
                                "Appearance",
                                Some(theme_label),
                                freya_icons::lucide::sun_moon(),
                                c,
                                Arc::new(|| {
                                    crate::app::navigation::push(Route::SettingsAppearance);
                                }),
                            ))
                            .child(section_label("More", c))
                            .child(nav_row(
                                "Advanced",
                                None,
                                freya_icons::lucide::wrench(),
                                c,
                                Arc::new(|| {
                                    crate::app::navigation::push(Route::SettingsAdvanced);
                                }),
                            ))
                            .child(nav_row(
                                "About & Help",
                                Some(env!("CARGO_PKG_VERSION")),
                                freya_icons::lucide::info(),
                                c,
                                Arc::new(|| {
                                    crate::app::navigation::push(Route::SettingsAbout);
                                }),
                            ))
                            .child(section_label("Session", c))
                            .child(
                                ListItem::new(if is_signing_out {
                                    "Signing out…"
                                } else {
                                    "Sign out"
                                })
                                .icon(freya_icons::lucide::log_out(), c.error)
                                .chevron()
                                .destructive()
                                .on_press(move |_| {
                                    if !is_signing_out {
                                        confirm_sign_out.set(true);
                                    }
                                }),
                            ),
                    ),
            )
            .maybe_child(
                (*confirm_sign_out.read()).then(|| sign_out_confirm(confirm_sign_out, signing_out)),
            )
    }
}

fn sign_out_confirm(mut open: State<bool>, mut signing_out: State<bool>) -> Element {
    confirm_dialog(
        "Sign out?",
        "This device will be signed out and its local data deleted. Without a key backup or another signed-in device, encrypted messages can't be read again.",
        "Sign out",
        move || open.set(false),
        move || {
            open.set(false);
            signing_out.set(true);
            // On tokio: a Freya task would be cancelled when this dialog unmounts.
            tokio::spawn(async {
                crate::utils::matrix::logout().await;
                crate::app::restart::restart();
            });
        },
    )
    .into_element()
}

/// Icon + text content for a settings `Button`.
pub(super) fn button_label(icon: bytes::Bytes, text: &'static str, c: AppColors) -> Rect {
    rect()
        .horizontal()
        .cross_align(Alignment::Center)
        .spacing(6.)
        .child(
            SvgViewer::new(icon)
                .color(c.on_surface)
                .width(Size::px(16.))
                .height(Size::px(16.)),
        )
        .child(label().text(text))
}

/// A paragraph under a section label (hints, errors), wrapping in the
/// page's margins.
pub(super) fn note(text: impl Into<String>, color: (u8, u8, u8)) -> Element {
    rect()
        .width(Size::fill())
        .padding(Gaps::new(4., 16., 8., 16.))
        .child(
            label()
                .width(Size::fill())
                .text(text.into())
                .font_size(13.)
                .color(color),
        )
        .into_element()
}

pub(super) fn section_label(text: &str, c: AppColors) -> Element {
    rect()
        .width(Size::fill())
        .padding(Gaps::new(12., 16., 4., 16.))
        .child(crate::ui::components::section_label(text, c))
        .into_element()
}

#[cfg(target_os = "android")]
pub(super) fn section_heading(text: &str, c: AppColors) -> Element {
    rect()
        .width(Size::fill())
        .padding(Gaps::new(8., 0., 4., 0.))
        .child(crate::ui::components::section_label(text, c))
        .into_element()
}

#[cfg(target_os = "android")]
pub(super) fn info_row(
    label_text: &str,
    value: &str,
    value_color: (u8, u8, u8),
    c: AppColors,
) -> Element {
    rect()
        .horizontal()
        .width(Size::fill())
        .cross_align(Alignment::Center)
        .content(Content::Flex)
        .child(
            label()
                .width(Size::flex(1.))
                .text(label_text.to_string())
                .font_size(14.)
                .color(c.on_surface_variant)
                .width(Size::flex(1.0)),
        )
        .child(
            label()
                .width(Size::flex(1.))
                .text(value.to_string())
                .font_size(14.)
                .color(value_color),
        )
        .into_element()
}

fn nav_row(
    title: &str,
    subtitle: Option<&str>,
    icon: bytes::Bytes,
    c: AppColors,
    on_press: Arc<dyn Fn()>,
) -> Element {
    let mut item = ListItem::new(title)
        .icon(icon, c.on_surface_variant)
        .chevron()
        .on_press(move |_| on_press());
    if let Some(subtitle) = subtitle {
        item = item.supporting(subtitle);
    }
    item.into_element()
}
