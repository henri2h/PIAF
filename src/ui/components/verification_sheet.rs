use freya::animation::*;
use freya::prelude::*;

use super::{HoverableExt, adaptive_sheet};
use crate::utils::const_values::AppColors;
use crate::utils::haptics::{self, Haptic};
use crate::utils::use_app_colors;
use crate::utils::use_watch;
use crate::utils::verification::{self, Answer, Flow};

/// The app-wide verification sheet (bottom sheet on Android, popup on
/// desktop), following `verification::flow()`. Mounted by both layouts.
#[derive(PartialEq)]
pub struct VerificationSheet;

/// Which screen: the content fades in again when it changes.
fn screen(flow: &Option<Flow>) -> u8 {
    match flow {
        None => 0,
        Some(Flow::Requested { .. }) => 1,
        Some(Flow::Incoming { .. }) => 2,
        Some(Flow::Starting { .. }) => 3,
        Some(Flow::Emojis { .. }) => 4,
        Some(Flow::WaitingConfirm { .. }) => 5,
        Some(Flow::Done { .. }) => 6,
        Some(Flow::Cancelled { .. }) => 7,
    }
}

impl Component for VerificationSheet {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let flow = use_watch(&verification::flow());
        let current = flow.read().clone();
        let step = screen(&current);
        let fade = use_animation_with_dependencies(&step, |conf, _| {
            conf.on_creation(OnCreation::Finish);
            conf.on_change(OnChange::Rerun);
            AnimNum::new(0., 1.).time(180).ease(Ease::Out)
        });
        let opacity = fade.get().value();
        use_side_effect_with_deps(&step, |&step| {
            if step == 6 {
                haptics::play(Haptic::HeavyClick);
            }
        });
        // Back closes the sheet (cancelling a flow still in progress).
        crate::app::navigation::use_back_handler(move |back| {
            if flow.peek().is_none() {
                return false;
            }
            if back == crate::app::navigation::Back::Handle {
                verification::answer(Answer::Dismiss);
            }
            true
        });

        let Some(current) = current else {
            return rect().into_element();
        };
        let body = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(8., 24., 16., 24.))
            .spacing(16.)
            .cross_align(Alignment::Center)
            .opacity(opacity)
            .children(content(&current, c));
        let title = match &current {
            Flow::Incoming { .. } => "Verification request",
            _ => "Verification",
        };
        adaptive_sheet(
            c,
            Some(title),
            || verification::answer(Answer::Dismiss),
            [body.into_element()],
        )
    }
}

fn content(flow: &Flow, c: AppColors) -> Vec<Element> {
    match flow {
        Flow::Requested { with } => vec![
            spinner(),
            headline(format!("Waiting for {with}…"), c),
            hint("Accept the request on the other device.", c),
            buttons([button("Cancel", None, c.primary, Answer::Dismiss)]),
        ],
        Flow::Incoming { from } => vec![
            icon(freya_icons::lucide::shield(), c.primary),
            headline(format!("{from} wants to verify"), c),
            hint(
                "You'll compare emojis on both screens to make sure your messages are secure.",
                c,
            ),
            buttons([
                button("Decline", None, c.primary, Answer::Decline),
                button("Accept", Some(c.primary), c.on_primary, Answer::Accept),
            ]),
        ],
        Flow::Starting { with } => vec![
            spinner(),
            headline(format!("Connecting to {with}…"), c),
            buttons([button("Cancel", None, c.primary, Answer::Dismiss)]),
        ],
        Flow::Emojis { emojis, .. } => vec![
            emoji_grid(emojis, c),
            hint(
                "Do these emojis appear on the other screen in the same order?",
                c,
            ),
            buttons([
                button("They don't match", None, c.error, Answer::Mismatch),
                button("They match", Some(c.primary), c.on_primary, Answer::Match),
            ]),
        ],
        Flow::WaitingConfirm { with } => vec![
            spinner(),
            headline(format!("Waiting for {with} to confirm…"), c),
        ],
        Flow::Done { with } => vec![
            icon(freya_icons::lucide::shield_check(), c.primary),
            headline(format!("{with} is verified"), c),
            buttons([button(
                "Done",
                Some(c.primary),
                c.on_primary,
                Answer::Dismiss,
            )]),
        ],
        Flow::Cancelled { reason } => vec![
            icon(freya_icons::lucide::circle_alert(), c.error),
            headline("Verification cancelled".to_string(), c),
            hint(reason, c),
            buttons([button("Close", None, c.primary, Answer::Dismiss)]),
        ],
    }
}

fn spinner() -> Element {
    rect()
        .padding(Gaps::new_all(8.))
        .child(CircularLoader::new().size(40.))
        .into_element()
}

fn icon(svg: Bytes, color: (u8, u8, u8)) -> Element {
    rect()
        .padding(Gaps::new_all(4.))
        .child(
            SvgViewer::new(svg)
                .color(color)
                .width(Size::px(48.))
                .height(Size::px(48.)),
        )
        .into_element()
}

fn headline(text: String, c: AppColors) -> Element {
    label()
        .width(Size::fill())
        .text_align(TextAlign::Center)
        .text(text)
        .font_size(18.)
        .font_weight(FontWeight::MEDIUM)
        .color(c.on_surface)
        .into_element()
}

fn hint(text: &str, c: AppColors) -> Element {
    label()
        .width(Size::fill())
        .text_align(TextAlign::Center)
        .text(text.to_string())
        .font_size(14.)
        .color(c.on_surface_variant)
        .into_element()
}

/// 4 + 3 emojis, each over its name.
fn emoji_grid(emojis: &[(String, String)], c: AppColors) -> Element {
    let (top, bottom) = verification::emoji_rows(emojis);
    let row = |emojis: &[(String, String)]| {
        rect()
            .horizontal()
            .main_align(Alignment::Center)
            .spacing(8.)
            .children(emojis.iter().map(|(symbol, name)| {
                rect()
                    .vertical()
                    .width(Size::px(72.))
                    .cross_align(Alignment::Center)
                    .spacing(4.)
                    .child(label().text(symbol.clone()).font_size(40.))
                    .child(
                        label()
                            .width(Size::fill())
                            .text_align(TextAlign::Center)
                            .text(name.clone())
                            .max_lines(1)
                            .text_overflow(TextOverflow::Ellipsis)
                            .font_size(12.)
                            .color(c.on_surface_variant),
                    )
                    .into_element()
            }))
            .into_element()
    };
    rect()
        .vertical()
        .width(Size::fill())
        .cross_align(Alignment::Center)
        .padding(Gaps::new(8., 0., 0., 0.))
        .spacing(16.)
        .child(row(top))
        .child(row(bottom))
        .into_element()
}

fn buttons<const N: usize>(buttons: [Element; N]) -> Element {
    rect()
        .horizontal()
        .width(Size::fill())
        .content(Content::Flex)
        .padding(Gaps::new(8., 0., 0., 0.))
        .spacing(8.)
        .children(buttons)
        .into_element()
}

/// A full-width action: filled with `background`, else a text button.
fn button(
    text: &'static str,
    background: Option<(u8, u8, u8)>,
    color: (u8, u8, u8),
    answer: Answer,
) -> Element {
    rect()
        .width(Size::fill())
        .padding(Gaps::new_symmetric(12., 16.))
        .corner_radius(24.)
        .center()
        .maybe(background.is_some(), |r| {
            r.background(background.unwrap_or_default())
        })
        .on_press(move |_| verification::answer(answer))
        .child(
            label()
                .text(text)
                .font_size(15.)
                .font_weight(FontWeight::MEDIUM)
                .color(color),
        )
        .hoverable(Size::flex(1.), Size::auto(), 24.)
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_are_distinct() {
        let with = || "Pixel".to_string();
        let flows = [
            None,
            Some(Flow::Requested { with: with() }),
            Some(Flow::Incoming { from: with() }),
            Some(Flow::Starting { with: with() }),
            Some(Flow::Emojis {
                with: with(),
                emojis: vec![],
            }),
            Some(Flow::WaitingConfirm { with: with() }),
            Some(Flow::Done { with: with() }),
            Some(Flow::Cancelled { reason: with() }),
        ];
        let screens: std::collections::HashSet<_> = flows.iter().map(screen).collect();
        assert_eq!(screens.len(), flows.len());
    }
}
