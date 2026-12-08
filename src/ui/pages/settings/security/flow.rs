use freya::prelude::*;
use freya_icons::lucide;
use freya_material_design::prelude::ButtonRippleExt;

use super::key_box::KeyBox;
use super::password_dialog::{PasswordDialog, secret_field};
use crate::ui::components::TextBox;
use crate::ui::components::{TextKind, TopAppBar, confirm_dialog, primary_button};
use crate::utils::const_values::AppColors;
use crate::utils::haptics::{self, Haptic};
use crate::utils::recovery::{self, Failure, KeyInput};
use crate::utils::{on_tokio, use_app_colors, use_watch};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum FlowKind {
    SetUp,
    EnterKey,
    ChangeKey,
    /// A new key that a recovery password opens too.
    SetPassword,
    /// Confirmed on the page already.
    ResetIdentity,
}

#[derive(Clone, PartialEq)]
enum Step {
    Intro,
    /// Choosing a recovery password; `error`: why the last one was refused.
    NewPassword {
        error: Option<String>,
    },
    Working,
    /// The server wants the password; `error`: the last one was refused.
    Password {
        error: Option<String>,
    },
    Failed(Failure),
    /// The new recovery key, until the user says it's saved.
    ShowKey(String),
    Done,
}

/// Set up / enter / change the recovery key, or reset encryption: a full
/// page over the security page, step by step.
#[derive(PartialEq)]
pub(super) struct RecoveryFlow {
    pub kind: FlowKind,
    /// The account's recovery opens with a recovery password too.
    pub has_passphrase: bool,
    pub on_close: EventHandler<()>,
}

impl Component for RecoveryFlow {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let kind = self.kind;
        let has_passphrase = self.has_passphrase;
        let mut step = use_state(|| match kind {
            FlowKind::SetUp | FlowKind::EnterKey | FlowKind::ChangeKey => Step::Intro,
            FlowKind::SetPassword => Step::NewPassword { error: None },
            FlowKind::ResetIdentity => Step::Working,
        });
        let mut saved = use_state(|| false);
        let mut leave_confirm = use_state(|| false);
        let key_input = use_state(String::new);
        let mut key_error: State<Option<String>> = use_state(|| None);
        // Unlocking: with the recovery password rather than the key.
        let mut unlock_with_password = use_state(|| has_passphrase);
        let unlock_password = use_state(String::new);
        // The recovery password the new key gets (set up, change).
        let mut passphrase: State<Option<String>> = use_state(|| None);
        let new_password = use_state(String::new);
        let new_password_again = use_state(String::new);
        let progress = use_watch(&recovery::progress());
        // Tasks belong to this flow, not to whatever started them: started
        // from the password dialog, a plain `spawn` died with the dialog
        // (closed by the step change), and the new key never showed.
        let scope = current_scope_id();

        // Creates a key (set up, change, reset) that `passphrase` opens too;
        // `password`: the account's, when the server asks for it.
        let mut run = move |password: Option<String>, replace_backup: bool| {
            step.set(Step::Working);
            let passphrase = passphrase.peek().clone();
            spawn_in_scope(
                async move {
                    let result = on_tokio(async move {
                        match kind {
                            FlowKind::SetUp => {
                                recovery::set_up(password, replace_backup, passphrase).await
                            }
                            FlowKind::ChangeKey | FlowKind::SetPassword => {
                                recovery::change_key(passphrase).await
                            }
                            FlowKind::ResetIdentity => recovery::reset_identity(password).await,
                            FlowKind::EnterKey => Err(Failure::Other("no key to create".into())),
                        }
                    })
                    .await
                    .unwrap_or_else(|| Err(Failure::Other("interrupted".into())));
                    step.set(match result {
                        Ok(key) => {
                            haptics::play(Haptic::Click);
                            Step::ShowKey(key)
                        }
                        Err(Failure::NeedsPassword) => Step::Password { error: None },
                        Err(Failure::WrongPassword) => Step::Password {
                            error: Some(Failure::WrongPassword.message()),
                        },
                        Err(f) => Step::Failed(f),
                    });
                },
                scope,
            );
        };

        let submit_new_password = move || {
            let checked =
                recovery::check_new_passphrase(&new_password.read(), &new_password_again.read());
            match checked {
                Ok(chosen) => {
                    passphrase.set(Some(chosen));
                    run(None, false);
                }
                Err(e) => step.set(Step::NewPassword { error: Some(e) }),
            }
        };

        // Opens recovery with a key or password; `wrong`: the text if refused.
        let mut unlock = move |secret: String, wrong: &'static str| {
            key_error.set(None);
            step.set(Step::Working);
            spawn_in_scope(
                async move {
                    let result = on_tokio(recovery::recover(secret))
                        .await
                        .unwrap_or_else(|| Err(Failure::Other("interrupted".into())));
                    match result {
                        Ok(()) => {
                            haptics::play(Haptic::Click);
                            step.set(Step::Done);
                        }
                        Err(e) => {
                            key_error.set(Some(match e {
                                Failure::WrongKey => wrong.into(),
                                e => e.message(),
                            }));
                            step.set(Step::Intro);
                        }
                    }
                },
                scope,
            );
        };
        let mut submit_key = move || {
            let input = key_input.read().clone();
            match recovery::check_key_input(&input) {
                KeyInput::Empty => {}
                KeyInput::Invalid => key_error.set(Some(
                    "That recovery key is not correct. Check it for typos.".into(),
                )),
                // A phrase typed here too: the account may have one we
                // didn't see.
                KeyInput::Key(secret) | KeyInput::Phrase(secret) => {
                    unlock(secret, "That recovery key is not correct")
                }
            }
        };
        let submit_unlock_password = move || {
            let input = unlock_password.read().trim().to_string();
            if !input.is_empty() {
                unlock(input, "That recovery password is not correct");
            }
        };
        let switch_unlock = move || {
            key_error.set(None);
            unlock_with_password.toggle();
        };

        use_hook(move || {
            if kind == FlowKind::ResetIdentity {
                run(None, false);
            }
        });

        // Close, unless a new key wasn't saved yet (or work is running).
        let on_close = self.on_close.clone();
        // A password being chosen goes back to the intro it came from.
        let close = move || -> bool {
            let (mut step, mut leave_confirm) = (step, leave_confirm);
            let now = step.peek().clone();
            match now {
                Step::Working => {}
                Step::ShowKey(_) if !*saved.peek() => leave_confirm.set(true),
                Step::NewPassword { .. } if kind != FlowKind::SetPassword => step.set(Step::Intro),
                _ => on_close.call(()),
            }
            true
        };
        let back_close = close.clone();
        crate::app::navigation::use_back_handler(move |back| {
            if back == crate::app::navigation::Back::Handle {
                back_close();
            }
            true
        });

        let current = step.read().clone();
        let title = match kind {
            FlowKind::SetUp => "Set up recovery",
            FlowKind::EnterKey => "Unlock your messages",
            FlowKind::ChangeKey => "Change recovery key",
            FlowKind::SetPassword => "Recovery password",
            FlowKind::ResetIdentity => "Reset encryption",
        };
        // What a new key replaces, for the warning before making one.
        let replaced = if has_passphrase {
            "Your current recovery key and recovery password will stop working."
        } else {
            "Your current recovery key will stop working."
        };
        let with_passphrase = passphrase.read().is_some();
        let body: Element = match current.clone() {
            Step::Intro if kind == FlowKind::EnterKey && *unlock_with_password.read() => {
                let submit_press = submit_unlock_password;
                page(
                    c,
                    lucide::lock_keyhole(),
                    c.primary,
                    "Enter your recovery password",
                    "The password you chose when you set up recovery, not your account \
                     password. With it, this session gets verified and can read your \
                     encrypted history.",
                )
                // Keyed apart from the key's field (same place): a reused
                // field kept the other's text, focus and keyboard.
                .child(
                    rect()
                        .key("unlock-password")
                        .width(Size::fill())
                        .child(secret_field(
                            unlock_password,
                            "Recovery password",
                            true,
                            submit_unlock_password,
                            c,
                        )),
                )
                .maybe_child(key_error.read().clone().map(|e| error_text(e, c)))
                .child(primary_button("Continue", false, submit_press, c))
                .child(text_button(
                    "Use your recovery key instead",
                    c,
                    switch_unlock,
                ))
                .into_element()
            }
            Step::Intro if kind == FlowKind::EnterKey => {
                let submit_press = submit_key;
                page(
                    c,
                    lucide::key_round(),
                    c.primary,
                    "Enter your recovery key",
                    "Your recovery key was shown when you set up recovery. With it, this \
                     session gets verified and can read your encrypted history.",
                )
                .child(rect().key("unlock-key").width(Size::fill()).child(TextBox {
                    value: key_input,
                    placeholder: "EsTc 1234 abcd …",
                    kind: TextKind::Code,
                    auto_focus: true,
                    icon: None,
                    on_submit: Some(EventHandler::new(move |_: String| submit_key())),
                }))
                .maybe_child(key_error.read().clone().map(|e| error_text(e, c)))
                .child(primary_button("Continue", false, submit_press, c))
                // Offered even when no password was seen: the account data
                // may not have reached this session yet.
                .child(text_button(
                    "Use your recovery password instead",
                    c,
                    switch_unlock,
                ))
                .into_element()
            }
            Step::Intro if kind == FlowKind::ChangeKey => page(
                c,
                lucide::rotate_ccw_key(),
                c.primary,
                "Change your recovery key",
                &format!("You'll get a new recovery key. {replaced}"),
            )
            .child(primary_button(
                "Continue",
                false,
                move || {
                    passphrase.set(None);
                    run(None, false);
                },
                c,
            ))
            .child(text_button(
                if has_passphrase {
                    "Choose a new recovery password too"
                } else {
                    "Add a recovery password too"
                },
                c,
                move || step.set(Step::NewPassword { error: None }),
            ))
            .into_element(),
            Step::Intro => page(
                c,
                lucide::shield_check(),
                c.primary,
                "Never lose your encrypted messages",
                "Recovery backs up the keys to your messages on your server, locked with a \
                 recovery key only you have. Enter it on a new device to read your history \
                 there.",
            )
            .child(primary_button(
                "Continue",
                false,
                move || {
                    passphrase.set(None);
                    run(None, false);
                },
                c,
            ))
            .child(text_button("Add a recovery password", c, move || {
                step.set(Step::NewPassword { error: None })
            }))
            .into_element(),
            Step::NewPassword { error } => {
                let submit_press = submit_new_password;
                let text = match kind {
                    FlowKind::SetUp => "Unlock your messages on a new device with this \
                        password, or with the recovery key shown next. Don't reuse your \
                        account password."
                        .to_string(),
                    _ => format!(
                        "It comes with a new recovery key. {replaced} Don't reuse your \
                         account password."
                    ),
                };
                page(
                    c,
                    lucide::lock_keyhole(),
                    c.primary,
                    "Choose a recovery password",
                    &text,
                )
                .child(secret_field(
                    new_password,
                    "Recovery password",
                    true,
                    submit_new_password,
                    c,
                ))
                .child(secret_field(
                    new_password_again,
                    "Repeat the password",
                    false,
                    submit_new_password,
                    c,
                ))
                .maybe_child(error.map(|e| error_text(e, c)))
                .child(primary_button("Continue", false, submit_press, c))
                .into_element()
            }
            Step::Working | Step::Password { .. } => {
                let p = progress.read().clone();
                let label_text = match (&current, &p, kind) {
                    (Step::Password { .. }, _, _) => "Waiting for your password…".to_string(),
                    (_, Some(p), _) => match p.percent {
                        Some(pct) => format!("{} {pct}%", p.label),
                        None => p.label.to_string(),
                    },
                    (_, None, FlowKind::EnterKey) if *unlock_with_password.read() => {
                        "Checking your password…".into()
                    }
                    (_, None, FlowKind::EnterKey) => "Checking your key…".into(),
                    _ => "Working…".into(),
                };
                let pct = p.and_then(|p| p.percent);
                rect()
                    .expanded()
                    .center()
                    .vertical()
                    .spacing(20.)
                    .padding(Gaps::new_all(24.))
                    .child(CircularLoader::new().size(40.))
                    .child(
                        label()
                            .width(Size::fill())
                            .text(label_text)
                            .text_align(TextAlign::Center)
                            .font_size(15.)
                            .color(c.on_surface_variant),
                    )
                    .maybe_child(pct.map(|pct| {
                        ProgressBar::new(pct as f32)
                            .width(Size::px(240.))
                            .show_progress(false)
                    }))
                    .into_element()
            }
            Step::Failed(failure) => {
                let mut page = page(
                    c,
                    lucide::triangle_alert(),
                    c.error,
                    "That didn't work",
                    &failure.message(),
                );
                if failure == Failure::BackupExists && kind == FlowKind::SetUp {
                    page = page
                        .child(primary_button(
                            "Replace the old backup",
                            false,
                            move || run(None, true),
                            c,
                        ))
                        .child(text_button("Cancel", c, {
                            let close = close.clone();
                            move || {
                                close();
                            }
                        }));
                } else {
                    page = page.child(primary_button(
                        "Try again",
                        false,
                        move || {
                            if matches!(kind, FlowKind::EnterKey) {
                                step.set(Step::Intro);
                            } else {
                                run(None, false);
                            }
                        },
                        c,
                    ));
                }
                page.into_element()
            }
            Step::ShowKey(key) => {
                let is_saved = *saved.read();
                page(
                    c,
                    lucide::key_round(),
                    c.primary,
                    "Save your recovery key",
                    if with_passphrase {
                        "Your recovery password unlocks your messages on a new device. Keep \
                         this key too, somewhere safe like a password manager: it works if you \
                         forget the password. Anyone with either can read your messages."
                    } else {
                        "Store it somewhere safe, like a password manager. You'll need it to \
                         read your messages on a new device. Anyone with it can read them too."
                    },
                )
                .child(KeyBox { key })
                .child(
                    rect()
                        .horizontal()
                        .width(Size::fill())
                        .content(Content::Flex)
                        .spacing(12.)
                        .padding(Gaps::new(8., 4., 8., 4.))
                        .cross_align(Alignment::Center)
                        .on_press(move |_| saved.toggle())
                        .child(Checkbox::new().selected(is_saved))
                        .child(
                            label()
                                .width(Size::flex(1.))
                                .text("I've saved my recovery key")
                                .font_size(15.)
                                .color(c.on_surface),
                        ),
                )
                .child(
                    Button::new()
                        .filled()
                        .expanded()
                        .width(Size::fill())
                        .enabled(is_saved)
                        .on_press(move |_| step.set(Step::Done))
                        .ripple()
                        .child(label().text("Continue").font_size(15.)),
                )
                .into_element()
            }
            Step::Done => {
                let (title, text) = match kind {
                    FlowKind::EnterKey => (
                        "You're all set",
                        "This session is verified and can read your encrypted history.",
                    ),
                    FlowKind::SetUp if with_passphrase => (
                        "Recovery is set up",
                        "Your keys are backed up. Use your recovery password or key to read \
                         your messages on a new device.",
                    ),
                    FlowKind::SetUp => (
                        "Recovery is set up",
                        "Your keys are backed up. Use your recovery key to read your messages on \
                         a new device.",
                    ),
                    FlowKind::ChangeKey | FlowKind::SetPassword if with_passphrase => (
                        "Recovery password set",
                        "Use it, or the new recovery key, to read your messages on a new device. \
                         The old ones no longer work.",
                    ),
                    FlowKind::ChangeKey | FlowKind::SetPassword => (
                        "Recovery key changed",
                        "Your old recovery key no longer works. Use the new one from now on.",
                    ),
                    FlowKind::ResetIdentity => (
                        "Encryption reset",
                        "Verify your other sessions again from the sessions list.",
                    ),
                };
                let on_close = self.on_close.clone();
                page(c, lucide::circle_check(), c.status_online, title, text)
                    .child(primary_button("Done", false, move || on_close.call(()), c))
                    .into_element()
            }
        };

        let password_prompt = match &current {
            Step::Password { error } => Some(PasswordDialog {
                message: "Enter your account password to finish setting up encryption.",
                error: error.clone(),
                on_cancel: EventHandler::new(move |_| {
                    step.set(match kind {
                        FlowKind::ResetIdentity => Step::Failed(Failure::NeedsPassword),
                        FlowKind::SetPassword => Step::NewPassword { error: None },
                        _ => Step::Intro,
                    })
                }),
                on_submit: EventHandler::new(move |password: String| run(Some(password), false)),
            }),
            _ => None,
        };

        let on_close = self.on_close.clone();
        let mut app_bar = TopAppBar::new(title);
        app_bar.on_back = Some(std::rc::Rc::new(move || {
            close();
        }));
        rect()
            .expanded()
            .vertical()
            .content(Content::Flex)
            .background(c.surface)
            .child(app_bar)
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(
                        rect()
                            .width(Size::fill())
                            .cross_align(Alignment::Center)
                            .child(
                                rect()
                                    .width(Size::fill())
                                    .max_width(Size::px(520.))
                                    .child(body),
                            ),
                    ),
            )
            .maybe_child(password_prompt)
            .maybe_child((*leave_confirm.read()).then(|| {
                confirm_dialog(
                    "Leave without saving?",
                    "You won't see this recovery key again. Without it, you can't read your \
                     messages on a new device. You can make a new key later.",
                    "Leave",
                    move || leave_confirm.set(false),
                    move || {
                        leave_confirm.set(false);
                        on_close.call(());
                    },
                )
            }))
    }
}

/// A step: big icon, title, text; the caller adds fields and buttons.
fn page(c: AppColors, icon: bytes::Bytes, tone: (u8, u8, u8), title: &str, text: &str) -> Rect {
    let (r, g, b) = tone;
    rect()
        .vertical()
        .width(Size::fill())
        .padding(Gaps::new(16., 24., 24., 24.))
        .spacing(20.)
        .child(
            rect()
                .width(Size::px(72.))
                .height(Size::px(72.))
                .corner_radius(36.)
                .center()
                .background((r, g, b, 36u8))
                .child(
                    SvgViewer::new(icon)
                        .color(tone)
                        .width(Size::px(36.))
                        .height(Size::px(36.)),
                ),
        )
        .child(
            label()
                .width(Size::fill())
                .text(title.to_string())
                .font_size(24.)
                .font_weight(FontWeight::MEDIUM)
                .color(c.on_surface),
        )
        .child(
            label()
                .width(Size::fill())
                .text(text.to_string())
                .font_size(15.)
                .color(c.on_surface_variant),
        )
}

fn text_button(text: &'static str, c: AppColors, mut on_press: impl FnMut() + 'static) -> Element {
    Button::new()
        .flat()
        .expanded()
        .width(Size::fill())
        .on_press(move |_| on_press())
        .child(label().text(text).font_size(15.).color(c.primary))
        .into_element()
}

fn error_text(text: String, c: AppColors) -> Label {
    label()
        .width(Size::fill())
        .text(text)
        .font_size(13.)
        .color(c.error)
}

#[cfg(test)]
mod tests {
    use freya::prelude::*;
    use freya_testing::prelude::launch_test;

    use super::{FlowKind, RecoveryFlow};

    fn app() -> impl IntoElement {
        use_init_theme(light_theme);
        rect()
            .width(Size::px(400.))
            .height(Size::px(800.))
            .child(RecoveryFlow {
                kind: FlowKind::EnterKey,
                has_passphrase: false,
                on_close: EventHandler::new(|_| {}),
            })
    }

    fn has_label(test: &mut freya_testing::prelude::TestingRunner, text: &str) -> bool {
        test.find(|_, element| {
            Label::try_downcast(element)
                .filter(|l| l.text.as_ref().starts_with(text))
                .map(|_| ())
        })
        .is_some()
    }

    #[test]
    fn malformed_key_is_refused_locally() {
        // `use_watch` bridges on tokio.
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _guard = runtime.enter();
        let mut test = launch_test(app);
        test.sync_and_update();
        assert!(has_label(&mut test, "Enter your recovery key"));
        // Base58, key-sized, but not a key.
        test.write_text("1".repeat(48));
        test.sync_and_update();
        test.press_key(Key::Named(NamedKey::Enter));
        test.sync_and_update();
        assert!(has_label(&mut test, "That recovery key is not correct"));
    }
}
