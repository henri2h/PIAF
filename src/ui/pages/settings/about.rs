use freya::prelude::*;
use freya_icons::lucide;

use crate::ui::components::{ListItem, TopAppBar, confirm_dialog};
use crate::utils::recovery::Failure;
use crate::utils::{account, on_tokio, use_app_colors};

const SOURCE_URL: &str = "https://github.com/henri2h/minestrix";
const ISSUES_URL: &str = "https://github.com/henri2h/minestrix/issues";
const LICENSE_URL: &str = "https://github.com/henri2h/minestrix/blob/rust/LICENSE";

fn open_url(url: &'static str) {
    Platform::get().open_url(url.to_string());
}

/// Version, source, bug reports, licence; clearing the cache.
#[derive(PartialEq)]
pub struct SettingsAbout {}

impl Component for SettingsAbout {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut confirm_clear = use_state(|| false);
        let mut clearing = use_state(|| false);
        let mut error: State<Option<String>> = use_state(|| None);
        crate::app::navigation::use_back_handler(move |back| {
            let mut confirm = confirm_clear;
            if !*confirm.peek() {
                return false;
            }
            if back == crate::app::navigation::Back::Handle {
                confirm.set(false);
            }
            true
        });
        let scope = current_scope_id();
        let is_clearing = *clearing.read();

        let homeserver = crate::utils::matrix::CLIENT
            .get()
            .map(|c| c.homeserver().to_string())
            .unwrap_or_default();

        let content = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(8., 0., 8., 0.))
            .child(super::section_label("PIAF", c))
            .child(
                ListItem::new("Version")
                    .icon(lucide::info(), c.on_surface_variant)
                    .supporting(env!("CARGO_PKG_VERSION")),
            )
            .child(
                ListItem::new("Homeserver")
                    .icon(lucide::server(), c.on_surface_variant)
                    .supporting(homeserver),
            )
            .child(super::section_label("Help", c))
            .child(
                ListItem::new("Report a problem")
                    .icon(lucide::bug(), c.on_surface_variant)
                    .supporting("Open an issue on GitHub")
                    .chevron()
                    .on_press(|_| open_url(ISSUES_URL)),
            )
            .child(
                ListItem::new("Source code")
                    .icon(lucide::code(), c.on_surface_variant)
                    .chevron()
                    .on_press(|_| open_url(SOURCE_URL)),
            )
            .child(
                ListItem::new("Licence")
                    .icon(lucide::scale(), c.on_surface_variant)
                    .supporting("GNU Affero General Public License v3")
                    .chevron()
                    .on_press(|_| open_url(LICENSE_URL)),
            )
            .child(super::section_label("Storage", c))
            .child(
                ListItem::new(if is_clearing {
                    "Clearing…"
                } else {
                    "Clear cache"
                })
                .icon(lucide::trash_2(), c.on_surface_variant)
                .supporting("Downloaded messages and media; fetched again after a restart")
                .on_press(move |_| {
                    if !*clearing.peek() {
                        confirm_clear.set(true);
                    }
                }),
            )
            .maybe_child(error.read().clone().map(|e| super::note(e, c.error)));

        let dialog = (*confirm_clear.read()).then(|| {
            confirm_dialog(
                "Clear the cache?",
                "PIAF restarts and downloads your chats again. Your keys, settings and drafts stay.",
                "Clear and restart",
                move || confirm_clear.set(false),
                move || {
                    confirm_clear.set(false);
                    clearing.set(true);
                    error.set(None);
                    spawn_in_scope(
                        async move {
                            let result: Result<(), Failure> = on_tokio(async {
                                account::clear_cache().await?;
                                crate::app::restart::restart()
                            })
                            .await
                            .unwrap_or_else(|| Err(Failure::Other("interrupted".into())));
                            clearing.set(false);
                            if let Err(e) = result {
                                error.set(Some(e.message()));
                            }
                        },
                        scope,
                    );
                },
            )
        });

        rect()
            .expanded()
            .vertical()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new("About & Help"))
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::flex(1.0))
                    .child(content),
            )
            .maybe_child(dialog)
    }
}
