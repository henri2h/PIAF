use freya::prelude::*;
use freya_icons::lucide;
use freya_material_design::prelude::ButtonRippleExt;
use matrix_sdk::encryption::VerificationState;
use matrix_sdk::encryption::recovery::RecoveryState;

use super::Action;
use crate::utils::const_values::AppColors;
use crate::utils::recovery::{Backup, Status};

pub(super) const AMBER: (u8, u8, u8) = (0xE0, 0x8F, 0x00);

/// The answer to "is my encryption OK?", from the most urgent problem down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hero {
    /// Verified, recovery on.
    Secure,
    /// The account has cross-signing but this session isn't part of it.
    Verify { with_device: bool, with_key: bool },
    /// No recovery: losing this session loses the history.
    SetUp,
    /// Recovery exists but this session lacks some of its secrets.
    Finish,
}

pub(super) fn choose(s: &Status) -> Hero {
    if s.has_identity && s.session != VerificationState::Verified {
        return Hero::Verify {
            with_device: s.can_verify_with_device,
            with_key: s.recovery != RecoveryState::Disabled,
        };
    }
    match s.recovery {
        _ if !s.has_identity => Hero::SetUp,
        RecoveryState::Enabled => Hero::Secure,
        RecoveryState::Incomplete => Hero::Finish,
        RecoveryState::Disabled | RecoveryState::Unknown => Hero::SetUp,
    }
}

/// The settings root's line under "Encryption & Sessions".
pub(crate) fn summary(s: &Status) -> &'static str {
    match choose(s) {
        Hero::Secure => "Verified",
        Hero::Verify { .. } => "Not verified",
        Hero::SetUp => "Recovery not set up",
        Hero::Finish => "Recovery incomplete",
    }
}

pub(super) fn hero_card(s: &Status, c: AppColors, on_action: EventHandler<Action>) -> Element {
    let hero = choose(s);
    let (icon, tone, title, body): (_, _, _, String) = match hero {
        Hero::Secure => (
            lucide::shield_check(),
            c.status_online,
            "Encryption is set up",
            match s.backup {
                Backup::Uploading(p) => format!(
                    "This session is verified and your messages are being backed up ({p}%)."
                ),
                _ => "This session is verified and your messages are backed up.".into(),
            },
        ),
        Hero::Verify {
            with_device,
            with_key,
        } => (
            lucide::shield_alert(),
            AMBER,
            "Verify this session",
            if with_device || with_key {
                "Confirm it's you to read your earlier encrypted messages here, and so your \
                 contacts can trust this session."
                    .into()
            } else {
                "No other verified session or recovery key is available. You can reset your \
                 encryption to start over: messages only readable with the old keys stay locked."
                    .into()
            },
        ),
        Hero::SetUp => (
            lucide::shield_x(),
            c.error,
            "Set up recovery",
            "Set up recovery so you never lose access to your encrypted messages, even if you \
             lose this device."
                .into(),
        ),
        Hero::Finish => (
            lucide::key_round(),
            AMBER,
            "Finish setting up recovery",
            "Enter your recovery key so this session can back up and read your encrypted history."
                .into(),
        ),
    };

    let use_key = "Use recovery key or password";
    let mut actions: Vec<(&'static str, Action)> = Vec::new();
    match hero {
        Hero::Secure => {}
        Hero::Verify {
            with_device,
            with_key,
        } => {
            if with_device {
                actions.push(("Verify with another device", Action::VerifyThisSession));
            }
            if with_key {
                actions.push((use_key, Action::EnterKey));
            }
            // Always offered: a verified session may be listed yet out of
            // reach (lost, signed out elsewhere), and the key forgotten.
            actions.push(if with_device || with_key {
                ("Can't verify? Reset encryption", Action::ResetIdentity)
            } else {
                ("Reset encryption", Action::ResetIdentity)
            });
        }
        Hero::SetUp => actions.push(("Set up recovery", Action::SetUp)),
        Hero::Finish => actions.push((use_key, Action::EnterKey)),
    }

    let (r, g, b) = tone;
    let mut buttons = rect().vertical().width(Size::fill()).spacing(8.);
    for (i, (text, action)) in actions.into_iter().enumerate() {
        let on_action = on_action.clone();
        let button = Button::new()
            .expanded()
            .width(Size::fill())
            .on_press(move |_| on_action.call(action));
        let button = if i == 0 {
            button.filled()
        } else {
            button.outline()
        };
        buttons = buttons.child(button.ripple().child(label().text(text).font_size(15.)));
    }

    rect()
        .vertical()
        .width(Size::fill())
        .padding(Gaps::new_all(20.))
        .spacing(16.)
        .corner_radius(24.)
        .background((r, g, b, 28u8))
        .child(
            rect()
                .horizontal()
                .width(Size::fill())
                .content(Content::Flex)
                .spacing(16.)
                .cross_align(Alignment::Center)
                .child(
                    rect()
                        .width(Size::px(52.))
                        .height(Size::px(52.))
                        .corner_radius(26.)
                        .center()
                        .background((r, g, b, 48u8))
                        .child(
                            SvgViewer::new(icon)
                                .color(tone)
                                .width(Size::px(28.))
                                .height(Size::px(28.)),
                        ),
                )
                .child(
                    label()
                        .width(Size::flex(1.))
                        .text(title)
                        .font_size(20.)
                        .font_weight(FontWeight::MEDIUM)
                        .color(c.on_surface),
                ),
        )
        .child(
            label()
                .width(Size::fill())
                .text(body)
                .font_size(14.)
                .color(c.on_surface_variant),
        )
        .maybe_child((hero != Hero::Secure).then_some(buttons))
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::recovery::Keys;

    fn status(recovery: RecoveryState, session: VerificationState, has_identity: bool) -> Status {
        Status {
            recovery,
            has_passphrase: false,
            backup: Backup::UpToDate,
            session,
            has_identity,
            can_verify_with_device: false,
            keys: Keys::default(),
            fingerprint: None,
        }
    }

    #[test]
    fn no_cross_signing_asks_to_set_up() {
        let s = status(
            RecoveryState::Disabled,
            VerificationState::Unverified,
            false,
        );
        assert_eq!(choose(&s), Hero::SetUp);
        assert_eq!(summary(&s), "Recovery not set up");
    }

    #[test]
    fn unverified_session_asks_to_verify() {
        let mut s = status(
            RecoveryState::Incomplete,
            VerificationState::Unverified,
            true,
        );
        s.can_verify_with_device = true;
        assert_eq!(
            choose(&s),
            Hero::Verify {
                with_device: true,
                with_key: true
            }
        );
        assert_eq!(summary(&s), "Not verified");
        let s = status(RecoveryState::Disabled, VerificationState::Unverified, true);
        assert_eq!(
            choose(&s),
            Hero::Verify {
                with_device: false,
                with_key: false
            }
        );
    }

    #[test]
    fn verified_session_by_recovery_state() {
        let ok = status(RecoveryState::Enabled, VerificationState::Verified, true);
        assert_eq!(choose(&ok), Hero::Secure);
        assert_eq!(summary(&ok), "Verified");
        let off = status(RecoveryState::Disabled, VerificationState::Verified, true);
        assert_eq!(choose(&off), Hero::SetUp);
        let partial = status(RecoveryState::Incomplete, VerificationState::Verified, true);
        assert_eq!(choose(&partial), Hero::Finish);
    }
}
