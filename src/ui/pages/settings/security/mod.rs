//! Settings › Encryption & Sessions: is encryption OK (hero card), recovery
//! and key backup, the account's sessions, and advanced key details.

use freya::prelude::*;
use freya_icons::lucide;
use matrix_sdk::encryption::VerificationState;
use matrix_sdk::encryption::recovery::RecoveryState;

use crate::ui::components::{ListItem, TopAppBar, confirm_dialog};
use crate::utils::const_values::AppColors;
use crate::utils::recovery::{self, Backup, Failure, Session, Status};
use crate::utils::{bridge_watch, on_tokio, use_app_colors, verification};

mod flow;
mod hero;
mod key_box;
pub(super) mod password_dialog;
mod session_sheet;
mod sessions;

use flow::{FlowKind, RecoveryFlow};
pub(crate) use hero::summary;
use password_dialog::PasswordDialog;
use session_sheet::SessionSheet;

/// What the page's buttons ask for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    VerifyThisSession,
    EnterKey,
    SetUp,
    ChangeKey,
    SetPassword,
    ResetIdentity,
}

#[derive(Clone, PartialEq)]
enum Confirm {
    ResetIdentity,
    SignOut(Vec<String>, SignOutScope),
}

/// Which sessions a sign-out confirmation is about, for its wording.
#[derive(Clone, Copy, PartialEq)]
enum SignOutScope {
    One,
    /// Not used for 90+ days.
    Inactive,
    AllOthers,
}

/// Sessions to sign out once the password is given; `error`: the last try.
#[derive(Clone, PartialEq)]
struct SignOutPrompt {
    ids: Vec<String>,
    error: Option<String>,
}

#[derive(PartialEq)]
pub struct SettingsSecurity {}

impl Component for SettingsSecurity {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut status: State<Option<Result<Status, Failure>>> = use_state(|| None);
        let mut sessions: State<Option<Result<Vec<Session>, Failure>>> = use_state(|| None);
        let mut flow: State<Option<FlowKind>> = use_state(|| None);
        let mut open_session: State<Option<String>> = use_state(|| None);
        let mut confirm: State<Option<Confirm>> = use_state(|| None);
        let mut sign_out_prompt: State<Option<SignOutPrompt>> = use_state(|| None);
        let mut notice: State<Option<String>> = use_state(|| None);
        let mut advanced = use_state(|| false);
        // Back closes the innermost dialog or the session sheet first.
        crate::app::navigation::use_back_handler(move |back| {
            let (mut prompt, mut confirm, mut open) = (sign_out_prompt, confirm, open_session);
            if back == crate::app::navigation::Back::Check {
                return prompt.peek().is_some()
                    || confirm.peek().is_some()
                    || open.peek().is_some();
            }
            if prompt.peek().is_some() {
                prompt.set(None);
            } else if confirm.peek().is_some() {
                confirm.set(None);
            } else if open.peek().is_some() {
                open.set(None);
            } else {
                return false;
            }
            true
        });

        // Page tasks belong to the page: started from a dialog, a plain
        // `spawn` would die with it.
        let scope = current_scope_id();
        let load_status = move || {
            spawn_in_scope(
                async move {
                    if let Some(s) = on_tokio(recovery::status()).await {
                        status.set(Some(s));
                    }
                },
                scope,
            );
        };
        let load_sessions = move || {
            spawn_in_scope(
                async move {
                    if let Some(s) = on_tokio(recovery::sessions()).await {
                        sessions.set(Some(s));
                    }
                },
                scope,
            );
        };
        use_hook(move || {
            load_status();
            load_sessions();
            bridge_watch(&recovery::changes(), move |_| load_status());
            bridge_watch(&verification::changed(), move |_| {
                load_status();
                load_sessions();
            });
        });

        let mut sign_out = move |ids: Vec<String>, password: Option<String>| {
            notice.set(None);
            spawn_in_scope(
                async move {
                    let result = on_tokio(recovery::sign_out_sessions(ids.clone(), password))
                        .await
                        .unwrap_or_else(|| Err(Failure::Other("interrupted".into())));
                    match result {
                        Ok(()) => {
                            sign_out_prompt.set(None);
                            open_session.set(None);
                            load_sessions();
                            load_status();
                        }
                        Err(Failure::NeedsPassword) => {
                            sign_out_prompt.set(Some(SignOutPrompt { ids, error: None }))
                        }
                        Err(Failure::WrongPassword) => sign_out_prompt.set(Some(SignOutPrompt {
                            ids,
                            error: Some(Failure::WrongPassword.message()),
                        })),
                        Err(e) => {
                            sign_out_prompt.set(None);
                            notice.set(Some(e.message()));
                        }
                    }
                },
                scope,
            );
        };

        let on_action = EventHandler::new(move |action: Action| match action {
            Action::VerifyThisSession => verification::verify_this_session(),
            Action::EnterKey => flow.set(Some(FlowKind::EnterKey)),
            Action::SetUp => flow.set(Some(FlowKind::SetUp)),
            Action::ChangeKey => flow.set(Some(FlowKind::ChangeKey)),
            Action::SetPassword => flow.set(Some(FlowKind::SetPassword)),
            Action::ResetIdentity => confirm.set(Some(Confirm::ResetIdentity)),
        });

        // A flow covers the whole page; the page's state stays here.
        if let Some(kind) = *flow.read() {
            let has_passphrase = matches!(&*status.read(), Some(Ok(s)) if s.has_passphrase);
            return RecoveryFlow {
                kind,
                has_passphrase,
                on_close: EventHandler::new(move |_| {
                    flow.set(None);
                    load_status();
                    load_sessions();
                }),
            }
            .into_element();
        }

        let status_now = status.read().clone();
        let sessions_now = sessions.read().clone();
        let this_verified = matches!(
            &status_now,
            Some(Ok(s)) if s.session == VerificationState::Verified
        );

        let mut content = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(8., 0., 24., 0.));
        content = content.child(
            rect()
                .width(Size::fill())
                .padding(Gaps::new(8., 16., 8., 16.))
                .child(match &status_now {
                    None => hero_placeholder(c),
                    Some(Ok(s)) => hero::hero_card(s, c, on_action.clone()),
                    Some(Err(e)) => load_failed(e, c, load_status),
                }),
        );
        if let Some(Ok(s)) = &status_now {
            content = content.children(recovery_section(s, c, on_action.clone()));
        }
        match &sessions_now {
            None => {
                content = content.child(section("Sessions", c)).child(
                    rect()
                        .width(Size::fill())
                        .height(Size::px(72.))
                        .center()
                        .child(CircularLoader::new().size(24.)),
                )
            }
            Some(Err(e)) => {
                content =
                    content
                        .child(section("Sessions", c))
                        .child(load_failed(e, c, load_sessions))
            }
            Some(Ok(list)) => {
                content = content.children(sessions::sessions_section(
                    list,
                    c,
                    EventHandler::new(move |id: String| open_session.set(Some(id))),
                    EventHandler::new(move |(ids, inactive): (Vec<String>, bool)| {
                        let which = if inactive {
                            SignOutScope::Inactive
                        } else {
                            SignOutScope::AllOthers
                        };
                        confirm.set(Some(Confirm::SignOut(ids, which)));
                    }),
                ));
            }
        }
        if let Some(text) = notice.read().clone() {
            content = content.child(
                label()
                    .width(Size::fill())
                    .margin(Gaps::new(4., 16., 4., 16.))
                    .text(text)
                    .font_size(13.)
                    .color(c.error),
            );
        }
        if let Some(Ok(s)) = &status_now {
            content = content.children(advanced_section(
                s,
                *advanced.read(),
                c,
                move || advanced.toggle(),
                on_action.clone(),
            ));
        }

        let sheet = open_session.read().clone().and_then(|id| {
            let list = sessions_now.clone()?.ok()?;
            let session = list.into_iter().find(|s| s.id == id)?;
            Some(SessionSheet {
                session,
                this_verified,
                on_close: EventHandler::new(move |_| open_session.set(None)),
                on_changed: EventHandler::new(move |_| load_sessions()),
                on_verify: EventHandler::new(move |id: String| {
                    open_session.set(None);
                    verification::verify_own_device(id);
                }),
                on_sign_out: EventHandler::new(move |id: String| {
                    confirm.set(Some(Confirm::SignOut(vec![id], SignOutScope::One)));
                }),
            })
        });

        let confirm_el = confirm.read().clone().map(|which| {
            let cancel = move || confirm.set(None);
            match which {
                Confirm::ResetIdentity => confirm_dialog(
                    "Reset encryption?",
                    "Only do this if you lost your recovery key and have no other verified \
                     session. Your other sessions and contacts will need to verify you again, \
                     and messages only readable with the old keys stay locked.",
                    "Reset",
                    cancel,
                    move || {
                        confirm.set(None);
                        flow.set(Some(FlowKind::ResetIdentity));
                    },
                ),
                Confirm::SignOut(ids, scope) => {
                    let (title, message) = match scope {
                        SignOutScope::One => (
                            "Sign out of this session?".to_string(),
                            "That device will need to sign in again.",
                        ),
                        SignOutScope::Inactive => (
                            match ids.len() {
                                1 => "Sign out of 1 inactive session?".to_string(),
                                n => format!("Sign out of {n} inactive sessions?"),
                            },
                            "Sessions not used for 90 days or more will need to sign in again.",
                        ),
                        SignOutScope::AllOthers => (
                            "Sign out of all other sessions?".to_string(),
                            "Every other device will need to sign in again.",
                        ),
                    };
                    confirm_dialog(title, message, "Sign out", cancel, move || {
                        confirm.set(None);
                        sign_out(ids.clone(), None);
                    })
                }
            }
        });

        let password_el = sign_out_prompt.read().clone().map(|prompt| {
            let ids = prompt.ids.clone();
            PasswordDialog {
                message: "Enter your account password to sign out.",
                error: prompt.error,
                on_cancel: EventHandler::new(move |_| sign_out_prompt.set(None)),
                on_submit: EventHandler::new(move |password: String| {
                    sign_out(ids.clone(), Some(password))
                }),
            }
        });

        rect()
            .expanded()
            .vertical()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new("Encryption & Sessions"))
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::flex(1.0))
                    .child(content),
            )
            .maybe_child(sheet)
            .maybe_child(confirm_el)
            .maybe_child(password_el)
            .into_element()
    }
}

fn section(text: &str, c: AppColors) -> Element {
    rect()
        .width(Size::fill())
        .padding(Gaps::new(16., 16., 4., 16.))
        .child(crate::ui::components::section_label(text, c))
        .into_element()
}

fn hero_placeholder(c: AppColors) -> Element {
    rect()
        .width(Size::fill())
        .height(Size::px(150.))
        .corner_radius(24.)
        .background(c.surface_container)
        .center()
        .child(CircularLoader::new().size(28.))
        .into_element()
}

fn load_failed(e: &Failure, c: AppColors, mut retry: impl FnMut() + 'static) -> Element {
    ListItem::new(e.message())
        .icon(lucide::triangle_alert(), c.error)
        .supporting("Tap to try again")
        .on_press(move |_| retry())
        .into_element()
}

fn recovery_section(s: &Status, c: AppColors, on_action: EventHandler<Action>) -> Vec<Element> {
    let verified = s.session == VerificationState::Verified;
    let recovery_line = match s.recovery {
        RecoveryState::Enabled if s.has_passphrase => "On · opens with your key or password",
        RecoveryState::Enabled => "On",
        RecoveryState::Incomplete => "Needs your recovery key on this session",
        // Setting it up needs this session's trust first.
        RecoveryState::Disabled if !verified && s.has_identity => {
            "Off · verify this session to set it up"
        }
        RecoveryState::Disabled => "Off",
        RecoveryState::Unknown => "Checking…",
    };
    let backup_line = match s.backup {
        Backup::Off => "Off".to_string(),
        Backup::Starting => "Starting…".to_string(),
        Backup::Uploading(p) => format!("Backing up… {p}%"),
        Backup::UpToDate => "Up to date".to_string(),
    };
    let mut actions: Vec<(&'static str, bytes::Bytes, Action)> = Vec::new();
    match s.recovery {
        RecoveryState::Disabled if verified || !s.has_identity => {
            actions.push(("Set up recovery", lucide::plus(), Action::SetUp))
        }
        RecoveryState::Enabled if verified => {
            actions.push((
                "Change recovery key",
                lucide::rotate_ccw_key(),
                Action::ChangeKey,
            ));
            actions.push((
                if s.has_passphrase {
                    "Change recovery password"
                } else {
                    "Add a recovery password"
                },
                lucide::lock_keyhole(),
                Action::SetPassword,
            ));
        }
        RecoveryState::Enabled | RecoveryState::Incomplete => actions.push((
            "Enter recovery key or password",
            lucide::key_round(),
            Action::EnterKey,
        )),
        _ => {}
    }

    let mut out = vec![
        section("Recovery", c),
        ListItem::new("Recovery")
            .icon(lucide::key_round(), c.on_surface_variant)
            .supporting(recovery_line)
            .into_element(),
        ListItem::new("Key backup")
            .icon(
                if s.backup == Backup::Off {
                    lucide::cloud_off()
                } else {
                    lucide::cloud_upload()
                },
                c.on_surface_variant,
            )
            .supporting(backup_line)
            .into_element(),
    ];
    for (text, icon, action) in actions {
        let on_action = on_action.clone();
        out.push(
            ListItem::with_headline(
                label()
                    .width(Size::fill())
                    .text(text)
                    .max_lines(1)
                    .font_size(15.)
                    .font_weight(FontWeight::MEDIUM)
                    .color(c.primary),
            )
            .icon(icon, c.primary)
            .chevron()
            .on_press(move |_| on_action.call(action))
            .into_element(),
        );
    }
    out
}

fn advanced_section(
    s: &Status,
    open: bool,
    c: AppColors,
    mut toggle: impl FnMut() + 'static,
    on_action: EventHandler<Action>,
) -> Vec<Element> {
    let mut out = vec![
        ListItem::new("Advanced")
            .icon(lucide::info(), c.on_surface_variant)
            .supporting("Cross-signing keys and this session's key")
            .trailing(
                SvgViewer::new(if open {
                    lucide::chevron_up()
                } else {
                    lucide::chevron_down()
                })
                .color(c.on_surface_variant)
                .width(Size::px(20.))
                .height(Size::px(20.)),
            )
            .on_press(move |_| toggle())
            .into_element(),
    ];
    if !open {
        return out;
    }
    let held = |has: bool| {
        if has {
            "Stored in this session"
        } else {
            "Not in this session"
        }
    };
    let rows = [
        (
            "Cross-signing",
            if s.has_identity {
                "Set up for your account"
            } else {
                "Not set up"
            }
            .to_string(),
        ),
        ("Master key", held(s.keys.master).to_string()),
        ("Self-signing key", held(s.keys.self_signing).to_string()),
        ("User-signing key", held(s.keys.user_signing).to_string()),
        (
            "Session key",
            s.fingerprint.clone().unwrap_or_else(|| "Unknown".into()),
        ),
        (
            "Session ID",
            crate::utils::matrix::CLIENT
                .get()
                .and_then(|c| c.device_id().map(|d| d.to_string()))
                .unwrap_or_default(),
        ),
    ];
    for (title, value) in rows {
        out.push(
            rect()
                .vertical()
                .width(Size::fill())
                .padding(Gaps::new(8., 16., 8., 52.))
                .spacing(2.)
                .child(
                    label()
                        .text(title)
                        .font_size(14.)
                        .font_weight(FontWeight::MEDIUM)
                        .color(c.on_surface),
                )
                .child(
                    label()
                        .width(Size::fill())
                        .text(value)
                        .font_size(13.)
                        .color(c.on_surface_variant),
                )
                .into_element(),
        );
    }
    out.push(
        ListItem::new("Reset encryption")
            .icon(lucide::triangle_alert(), c.error)
            .supporting("If you lost your recovery key and every verified session")
            .destructive()
            .on_press(move |_| on_action.call(Action::ResetIdentity))
            .into_element(),
    );
    out
}
