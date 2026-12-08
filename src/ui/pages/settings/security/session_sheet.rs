use freya::prelude::*;
use freya_icons::lucide;

use super::sessions::{activity_label, session_icon, verified_badge};
use crate::ui::components::TextBox;
use crate::ui::components::{ListItem, TextKind, adaptive_sheet};
use crate::utils::recovery::{self, Session};
use crate::utils::{on_tokio, use_app_colors};

/// A session's details: rename, verify, sign out.
#[derive(PartialEq)]
pub(super) struct SessionSheet {
    pub session: Session,
    /// Verifying another session needs this one's trust.
    pub this_verified: bool,
    pub on_close: EventHandler<()>,
    /// Renamed: the list reloads.
    pub on_changed: EventHandler<()>,
    pub on_verify: EventHandler<String>,
    pub on_sign_out: EventHandler<String>,
}

impl Component for SessionSheet {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let session = self.session.clone();
        let name = use_state(|| session.name.clone());
        let mut saving = use_state(|| false);
        let mut error: State<Option<String>> = use_state(|| None);

        let save = {
            let id = session.id.clone();
            let current_name = session.name.clone();
            let on_changed = self.on_changed.clone();
            move || {
                let new_name = name.read().trim().to_string();
                if new_name.is_empty() || new_name == current_name || *saving.peek() {
                    return;
                }
                saving.set(true);
                error.set(None);
                let (id, on_changed) = (id.clone(), on_changed.clone());
                spawn(async move {
                    let result = on_tokio(recovery::rename_session(id, new_name))
                        .await
                        .unwrap_or_else(|| Err(recovery::Failure::Other("cancelled".into())));
                    saving.set(false);
                    match result {
                        Ok(()) => on_changed.call(()),
                        Err(e) => error.set(Some(e.message())),
                    }
                });
            }
        };
        let mut save_submit = save.clone();
        let mut save_press = save;

        let changed = name.read().trim() != session.name && !name.read().trim().is_empty();
        let header = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(4., 16., 8., 16.))
            .spacing(6.)
            .child(
                rect()
                    .horizontal()
                    .spacing(12.)
                    .cross_align(Alignment::Center)
                    .child(
                        SvgViewer::new(session_icon(&session.name))
                            .color(c.on_surface_variant)
                            .width(Size::px(28.))
                            .height(Size::px(28.)),
                    )
                    .child(verified_badge(session.verified, c)),
            )
            .child(
                label()
                    .width(Size::fill())
                    .text(format!(
                        "{} · Session ID {}",
                        activity_label(&session, crate::utils::now_ms()),
                        session.id
                    ))
                    .font_size(13.)
                    .color(c.on_surface_variant),
            );

        let rename = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(8., 16., 8., 16.))
            .spacing(8.)
            .child(crate::ui::components::section_label("Session name", c))
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .content(Content::Flex)
                    .spacing(8.)
                    .cross_align(Alignment::Center)
                    .child(rect().width(Size::flex(1.)).child(TextBox {
                        value: name,
                        placeholder: "Session name",
                        kind: TextKind::Plain,
                        auto_focus: false,
                        icon: None,
                        on_submit: Some(EventHandler::new(move |_: String| save_submit())),
                    }))
                    // Freya dims a disabled button by 10% only: Material's 38%
                    // so it reads as disabled until the name changes.
                    .child(
                        rect()
                            .opacity(if changed && !*saving.read() { 1. } else { 0.38 })
                            .child(
                                Button::new()
                                    .filled()
                                    .enabled(changed && !*saving.read())
                                    .on_press(move |_| save_press())
                                    .child(label().text(if *saving.read() {
                                        "Saving…"
                                    } else {
                                        "Save"
                                    })),
                            ),
                    ),
            )
            .child(
                label()
                    .width(Size::fill())
                    .text("Session names are visible to people you talk to.")
                    .font_size(12.)
                    .color(c.on_surface_muted),
            )
            .maybe_child(error.read().clone().map(|e| {
                label()
                    .width(Size::fill())
                    .text(e)
                    .font_size(13.)
                    .color(c.error)
            }));

        let verify = (!session.current && !session.verified && self.this_verified).then(|| {
            let on_verify = self.on_verify.clone();
            let id = session.id.clone();
            ListItem::new("Verify session")
                .icon(lucide::shield_check(), c.on_surface_variant)
                .supporting("Compare emojis with that device")
                .on_press(move |_| on_verify.call(id.clone()))
                .into_element()
        });
        let verify_hint =
            (!session.current && !session.verified && !self.this_verified).then(|| {
                ListItem::new("Verify this session first")
                    .icon(lucide::info(), c.on_surface_muted)
                    .supporting("Then you can verify your other sessions from here")
                    .into_element()
            });
        let sign_out = (!session.current).then(|| {
            let on_sign_out = self.on_sign_out.clone();
            let id = session.id.clone();
            ListItem::new("Sign out of this session")
                .icon(lucide::log_out(), c.error)
                .destructive()
                .on_press(move |_| on_sign_out.call(id.clone()))
                .into_element()
        });

        let on_close = self.on_close.clone();
        let mut body = vec![header.into_element(), rename.into_element()];
        body.extend(verify);
        body.extend(verify_hint);
        body.extend(sign_out);
        body.push(rect().height(Size::px(8.)).into_element());
        adaptive_sheet(c, Some(&session.name), move || on_close.call(()), body)
    }
}
