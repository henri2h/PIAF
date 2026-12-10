//! A poll in a bubble: the question, one row per answer (tap to vote), its
//! count and bar once results show, and a footer with the votes.

use std::rc::Rc;

use freya::prelude::*;
use matrix_sdk_ui::timeline::PollState;

use super::PressGuard;
use crate::ui::components::HoverableExt;
use crate::utils::const_values::AppColors;
use crate::utils::haptics::{self, Haptic};
use crate::utils::polls::{AnswerView, PollView};

/// A bubble's poll: fits beside the avatar on a phone; long answers wrap.
pub(super) const POLL_W: f32 = 280.;
const MARK: f32 = 18.;

/// Sends a vote: the poll's event id and the chosen answer ids (empty
/// withdraws the vote).
pub(super) type OnVote = Rc<dyn Fn(String, Vec<String>)>;

pub(super) struct PollCtx<'a> {
    pub poll: &'a PollState,
    /// The poll's event; `None` while it is still being sent.
    pub event_id: Option<String>,
    pub my_user_id: Option<&'a str>,
    pub is_me: bool,
    pub on_vote: OnVote,
    pub guard: PressGuard,
    pub width: Size,
}

pub(super) fn poll_content(cx: PollCtx, c: AppColors) -> Element {
    let view = PollView::new(&cx.poll.results(), cx.my_user_id);
    let (text, muted) = if cx.is_me {
        (c.bubble_me_text, c.timestamp_me)
    } else {
        (c.bubble_other_text, c.on_surface_muted)
    };
    let kind = if view.max_selections > 1 {
        format!("Poll · choose up to {}", view.max_selections)
    } else {
        "Poll".to_string()
    };
    let header = rect()
        .horizontal()
        .cross_align(Alignment::Center)
        .spacing(6.)
        .child(
            SvgViewer::new(freya_icons::lucide::chart_bar())
                .width(Size::px(14.))
                .height(Size::px(14.))
                .color(muted),
        )
        .child(label().text(kind).font_size(12.).color(muted));
    let question = label()
        .width(Size::fill())
        .text(view.question.clone())
        .font_size(15.)
        .font_weight(FontWeight::SEMI_BOLD)
        .color(text);

    let answers = view
        .answers
        .iter()
        .map(|answer| answer_row(answer, &view, &cx, text, muted, c))
        .collect::<Vec<_>>();

    rect()
        .vertical()
        .width(cx.width.clone())
        .spacing(8.)
        .padding(Gaps::new(2., 0., 2., 0.))
        .child(header)
        .child(question)
        .child(
            rect()
                .vertical()
                .width(Size::fill())
                .spacing(4.)
                .children(answers),
        )
        .child(label().text(view.footer()).font_size(12.).color(muted))
        .into_element()
}

fn answer_row(
    answer: &AnswerView,
    view: &PollView,
    cx: &PollCtx,
    text: (u8, u8, u8),
    muted: (u8, u8, u8),
    c: AppColors,
) -> Element {
    let shows = view.shows_results();
    let highlight = answer.mine || answer.winner;
    // The bar's track and fill, readable in either bubble.
    let track = (muted.0, muted.1, muted.2, 60u8);
    let fill = if highlight {
        c.primary
    } else {
        (muted.0, muted.1, muted.2)
    };
    let share = if view.voters > 0 {
        answer.votes as f32 / view.voters as f32
    } else {
        0.
    };

    let mark = {
        let square = view.max_selections > 1;
        let radius = if square { 4. } else { MARK / 2. };
        let base = rect()
            .width(Size::px(MARK))
            .height(Size::px(MARK))
            .corner_radius(radius)
            .center();
        if answer.mine {
            base.background(c.primary).child(
                SvgViewer::new(freya_icons::lucide::check())
                    .width(Size::px(12.))
                    .height(Size::px(12.))
                    .color(c.on_primary),
            )
        } else {
            base.border(Border::new().fill(muted).width(2.))
        }
    };

    let top = rect()
        .horizontal()
        .width(Size::fill())
        .content(Content::Flex)
        .cross_align(Alignment::Center)
        .spacing(10.)
        .child(mark)
        .child(
            label()
                .width(Size::flex(1.))
                .text(answer.text.clone())
                .font_size(14.)
                .font_weight(if answer.winner {
                    FontWeight::SEMI_BOLD
                } else {
                    FontWeight::NORMAL
                })
                .color(text),
        )
        .maybe_child(shows.then(|| {
            label()
                .text(answer.votes.to_string())
                .font_size(12.)
                .font_weight(FontWeight::MEDIUM)
                .color(if highlight { c.primary } else { muted })
        }));

    let bar = shows.then(|| {
        rect()
            .width(Size::fill())
            .height(Size::px(6.))
            .corner_radius(3.)
            .background(track)
            .child(
                rect()
                    .width(Size::percent(share * 100.))
                    .height(Size::fill())
                    .corner_radius(3.)
                    .background(fill),
            )
    });

    let mut row = rect()
        .vertical()
        .width(Size::fill())
        .padding(Gaps::new(6., 4., 6., 4.))
        .spacing(6.)
        .child(top)
        .maybe_child(bar);

    // A tap votes (or changes the vote) while the poll is open and sent.
    let next = cx
        .event_id
        .clone()
        .and_then(|id| Some((id, view.selection_after_tap(&answer.id)?)));
    if let Some((poll_id, answers)) = next {
        let (on_vote, guard) = (cx.on_vote.clone(), cx.guard);
        row = row.on_press(move |e: Event<PressEventData>| {
            if !guard.allows() {
                return;
            }
            // A vote, not a press on what holds the poll (a post opens).
            e.stop_propagation();
            haptics::play(Haptic::Click);
            on_vote(poll_id.clone(), answers.clone());
        });
        return row.hoverable(Size::fill(), Size::auto(), 8.);
    }
    row.into_element()
}
