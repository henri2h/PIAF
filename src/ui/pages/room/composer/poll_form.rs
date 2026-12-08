//! Creating a poll: the question, its answers (2 to 20), single or multiple
//! choice, results shown as votes come in or only at the end.

use std::sync::Arc;

use freya::prelude::*;
use tokio::sync::mpsc::UnboundedSender;

use crate::app::navigation::{Back, use_back_handler};
use crate::ui::components::{IconButton, TextBox, TextKind, adaptive_sheet, dialog_button};
use crate::utils::const_values::AppColors;
use crate::utils::polls::{MAX_ANSWERS, MIN_ANSWERS, can_create};
use crate::utils::use_app_colors;

use super::super::MsgAction;

/// Answers as `(stable id, text)`: rows are keyed by the id, so removing one
/// doesn't hand its neighbours' text fields to each other.
type Answers = State<Vec<(u64, String)>>;

/// The answers' list stops growing on screen here and scrolls.
const LIST_MAX_H: f32 = 264.;
const ROW_H: f32 = 52.;

pub(super) struct PollForm {
    pub open: State<bool>,
    pub action_tx: Arc<UnboundedSender<MsgAction>>,
    /// The new poll lands at the end: scrolled there.
    pub timeline_scroll: ScrollController,
}

impl PartialEq for PollForm {
    fn eq(&self, other: &Self) -> bool {
        self.open == other.open
            && Arc::ptr_eq(&self.action_tx, &other.action_tx)
            && self.timeline_scroll == other.timeline_scroll
    }
}

impl Component for PollForm {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut open = self.open;
        let question = use_state(String::new);
        let answers: Answers = use_state(|| vec![(0, String::new()), (1, String::new())]);
        let mut next_id = use_state(|| 2u64);
        let multiple = use_state(|| false);
        let undisclosed = use_state(|| false);
        use_back_handler(move |back| {
            if back == Back::Handle {
                let mut open = open;
                open.set(false);
            }
            true
        });

        let texts: Vec<String> = answers.read().iter().map(|(_, t)| t.clone()).collect();
        let ready = can_create(&question.read(), &texts);
        let count = texts.len();

        let tx = self.action_tx.clone();
        let mut timeline_scroll = self.timeline_scroll;
        let create = move || {
            let texts: Vec<String> = answers.peek().iter().map(|(_, t)| t.clone()).collect();
            if !can_create(&question.peek(), &texts) {
                return;
            }
            let _ = tx.send(MsgAction::SendPoll {
                question: question.peek().clone(),
                answers: texts,
                multiple: *multiple.peek(),
                undisclosed: *undisclosed.peek(),
            });
            timeline_scroll.scroll_to(ScrollPosition::End, Direction::Vertical);
            open.set(false);
        };

        let rows = answers
            .read()
            .iter()
            .enumerate()
            .map(|(index, (id, _))| {
                rect()
                    .key(id)
                    .width(Size::fill())
                    .child(AnswerField {
                        id: *id,
                        index,
                        answers,
                        removable: count > MIN_ANSWERS,
                    })
                    .into_element()
            })
            .collect::<Vec<_>>();
        let list_h = (count as f32 * ROW_H).min(LIST_MAX_H);

        let add = (count < MAX_ANSWERS).then(|| {
            let mut answers = answers;
            rect()
                .horizontal()
                .cross_align(Alignment::Center)
                .spacing(8.)
                .padding(Gaps::new(6., 4., 6., 4.))
                .on_press(move |_| {
                    let id = *next_id.peek();
                    next_id.set(id + 1);
                    answers.write().push((id, String::new()));
                })
                .child(
                    SvgViewer::new(freya_icons::lucide::plus())
                        .width(Size::px(18.))
                        .height(Size::px(18.))
                        .color(c.primary),
                )
                .child(
                    label()
                        .text("Add an answer")
                        .font_size(14.)
                        .font_weight(FontWeight::MEDIUM)
                        .color(c.primary),
                )
        });

        let mut create_button = create;
        let buttons = rect()
            .horizontal()
            .width(Size::fill())
            .main_align(Alignment::End)
            .spacing(8.)
            .child(dialog_button(
                "Cancel",
                None,
                c.primary,
                EventHandler::new(move |_| open.set(false)),
            ))
            .child(
                rect()
                    .opacity(if ready { 1. } else { 0.4 })
                    .child(dialog_button(
                        "Create poll",
                        Some(c.primary),
                        c.on_primary,
                        EventHandler::new(move |_| create_button()),
                    )),
            );

        let body = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(4., 16., 12., 16.))
            .spacing(10.)
            .child(field_label("Question", c))
            .child(TextBox {
                value: question,
                placeholder: "Ask something",
                kind: TextKind::Plain,
                auto_focus: !cfg!(target_os = "android"),
                icon: None,
                on_submit: None,
            })
            .child(field_label("Answers", c))
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::px(list_h))
                    .child(rect().vertical().width(Size::fill()).children(rows)),
            )
            .maybe_child(add)
            .child(toggle_row("Allow several answers", multiple, c))
            .child(toggle_row(
                "Show results only when the poll ends",
                undisclosed,
                c,
            ))
            .child(buttons)
            .into_element();

        adaptive_sheet(c, Some("New poll"), move || open.set(false), [body])
    }
}

/// One answer's field, kept in sync with `answers[index]`.
#[derive(PartialEq)]
struct AnswerField {
    id: u64,
    index: usize,
    answers: Answers,
    removable: bool,
}

impl Component for AnswerField {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut answers = self.answers;
        let id = self.id;
        let text = use_state(|| {
            answers
                .peek()
                .iter()
                .find(|(i, _)| *i == id)
                .map(|(_, t)| t.clone())
                .unwrap_or_default()
        });
        use_side_effect(move || {
            let value = text.read().clone();
            let mut list = answers.write_unchecked();
            if let Some(entry) = list.iter_mut().find(|(i, _)| *i == id)
                && entry.1 != value
            {
                entry.1 = value;
            }
        });
        let placeholder = PLACEHOLDERS
            .get(self.index)
            .copied()
            .unwrap_or("Another answer");
        rect()
            .horizontal()
            .width(Size::fill())
            .height(Size::px(ROW_H))
            .content(Content::Flex)
            .cross_align(Alignment::Center)
            .spacing(4.)
            .child(rect().width(Size::flex(1.)).child(TextBox {
                value: text,
                placeholder,
                kind: TextKind::Plain,
                auto_focus: false,
                icon: None,
                on_submit: None,
            }))
            .maybe_child(self.removable.then(|| {
                IconButton::new(
                    freya_icons::lucide::circle_minus(),
                    c.on_surface_variant,
                    move |_| {
                        answers.write().retain(|(i, _)| *i != id);
                    },
                )
                .tooltip("Remove")
                .size(36., 18.)
            }))
    }
}

const PLACEHOLDERS: [&str; 2] = ["First answer", "Second answer"];

fn field_label(text: &'static str, c: AppColors) -> Element {
    label()
        .text(text)
        .font_size(12.)
        .font_weight(FontWeight::MEDIUM)
        .color(c.primary)
        .into_element()
}

fn toggle_row(text: &'static str, value: State<bool>, c: AppColors) -> Element {
    rect()
        .horizontal()
        .width(Size::fill())
        .content(Content::Flex)
        .cross_align(Alignment::Center)
        .padding(Gaps::new(2., 0., 2., 0.))
        .child(
            label()
                .text(text)
                .font_size(14.)
                .width(Size::flex(1.))
                .color(c.on_surface),
        )
        .child(Switch::new(value))
        .into_element()
}
