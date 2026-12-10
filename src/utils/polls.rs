//! Polls (MSC3381, the `org.matrix.msc3381.poll.*` events Element and others
//! send): what a poll bubble shows, what a tap on an answer votes, and the
//! events to create one.

use std::collections::HashMap;

use matrix_sdk::ruma::events::poll::start::PollKind;
use matrix_sdk::ruma::events::poll::unstable_start::{
    NewUnstablePollStartEventContent, UnstablePollAnswer, UnstablePollAnswers,
    UnstablePollStartContentBlock,
};
use matrix_sdk_ui::timeline::PollResult;

/// Answers a poll can have (the spec's limits).
pub const MIN_ANSWERS: usize = 2;
pub const MAX_ANSWERS: usize = 20;

/// One answer as shown.
#[derive(Clone, Debug, PartialEq)]
pub struct AnswerView {
    pub id: String,
    pub text: String,
    pub votes: usize,
    /// The user picked it.
    pub mine: bool,
    /// The most voted (ties included), once the poll ended.
    pub winner: bool,
}

/// A poll as its bubble shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct PollView {
    pub question: String,
    pub answers: Vec<AnswerView>,
    /// People who voted (each counted once, whatever they picked).
    pub voters: usize,
    /// At most this many answers per person.
    pub max_selections: usize,
    /// Results hidden until it ends.
    pub undisclosed: bool,
    pub ended: bool,
}

/// A poll's content and votes, as the SDK aggregates them.
pub struct PollParts<'a> {
    pub question: &'a str,
    pub undisclosed: bool,
    pub max_selections: u64,
    /// `(id, text)` in order.
    pub answers: Vec<(&'a str, &'a str)>,
    /// Answer id → who picked it.
    pub votes: &'a HashMap<String, Vec<String>>,
    pub ended: bool,
}

impl PollView {
    pub fn new(result: &PollResult, my_user_id: Option<&str>) -> Self {
        Self::from_parts(
            PollParts {
                question: &result.question,
                undisclosed: result.kind == PollKind::Undisclosed,
                max_selections: result.max_selections,
                answers: result
                    .answers
                    .iter()
                    .map(|a| (a.id.as_str(), a.text.as_str()))
                    .collect(),
                votes: &result.votes,
                ended: result.end_time.is_some(),
            },
            my_user_id,
        )
    }

    pub fn from_parts(p: PollParts, my_user_id: Option<&str>) -> Self {
        let count = |id: &str| p.votes.get(id).map_or(0, Vec::len);
        let top = p.answers.iter().map(|(id, _)| count(id)).max().unwrap_or(0);
        let mut voters: Vec<&String> = p.votes.values().flatten().collect();
        voters.sort();
        voters.dedup();
        Self {
            question: p.question.to_string(),
            answers: p
                .answers
                .iter()
                .map(|(id, text)| AnswerView {
                    id: id.to_string(),
                    text: text.to_string(),
                    votes: count(id),
                    mine: my_user_id.is_some_and(|me| {
                        p.votes
                            .get(*id)
                            .is_some_and(|who| who.iter().any(|u| u == me))
                    }),
                    winner: p.ended && top > 0 && count(id) == top,
                })
                .collect(),
            voters: voters.len(),
            max_selections: (p.max_selections as usize).max(1),
            undisclosed: p.undisclosed,
            ended: p.ended,
        }
    }

    pub fn has_voted(&self) -> bool {
        self.answers.iter().any(|a| a.mine)
    }

    /// Counts show once it ended, or for an open (disclosed) poll once the
    /// user voted, so a vote isn't swayed by the others'.
    pub fn shows_results(&self) -> bool {
        self.ended || (!self.undisclosed && self.has_voted())
    }

    /// The user's answers after tapping `tapped`: with one choice, it
    /// replaces the vote; with several, it toggles, a full selection taking
    /// no more. `None`: nothing changes.
    pub fn selection_after_tap(&self, tapped: &str) -> Option<Vec<String>> {
        if self.ended {
            return None;
        }
        let mine: Vec<String> = self
            .answers
            .iter()
            .filter(|a| a.mine)
            .map(|a| a.id.clone())
            .collect();
        if self.max_selections == 1 {
            return (mine != [tapped]).then(|| vec![tapped.to_string()]);
        }
        if mine.iter().any(|id| id == tapped) {
            return Some(mine.into_iter().filter(|id| id != tapped).collect());
        }
        (mine.len() < self.max_selections).then(|| {
            let mut next = mine;
            next.push(tapped.to_string());
            next
        })
    }

    /// The line under the answers.
    pub fn footer(&self) -> String {
        let votes = match self.voters {
            0 => "No votes".to_string(),
            1 => "1 vote".to_string(),
            n => format!("{n} votes"),
        };
        if self.ended {
            format!("Final results · {votes}")
        } else if self.undisclosed {
            if self.has_voted() {
                "Results will show when the poll ends".to_string()
            } else {
                format!("{votes} · results when the poll ends")
            }
        } else if self.has_voted() {
            votes
        } else {
            format!("{votes} · vote to see the results")
        }
    }
}

/// A new poll: `answers` trimmed, empty ones dropped. `None` without a
/// question or with too few answers.
pub fn new_poll(
    question: &str,
    answers: &[String],
    multiple: bool,
    undisclosed: bool,
) -> Option<NewUnstablePollStartEventContent> {
    let question = question.trim();
    let answers: Vec<&str> = answers
        .iter()
        .map(|a| a.trim())
        .filter(|a| !a.is_empty())
        .take(MAX_ANSWERS)
        .collect();
    if question.is_empty() || answers.len() < MIN_ANSWERS {
        return None;
    }
    let list = UnstablePollAnswers::try_from(
        answers
            .iter()
            .enumerate()
            .map(|(i, text)| UnstablePollAnswer::new(format!("{}", i + 1), *text))
            .collect::<Vec<_>>(),
    )
    .ok()?;
    let mut block = UnstablePollStartContentBlock::new(question, list);
    block.kind = if undisclosed {
        PollKind::Undisclosed
    } else {
        PollKind::Disclosed
    };
    block.max_selections = if multiple {
        (answers.len() as u32).into()
    } else {
        1u32.into()
    };
    // Clients without polls show this.
    let fallback = std::iter::once(question.to_string())
        .chain(
            answers
                .iter()
                .enumerate()
                .map(|(i, a)| format!("{}. {a}", i + 1)),
        )
        .collect::<Vec<_>>()
        .join("\n");
    Some(NewUnstablePollStartEventContent::plain_text(
        fallback, block,
    ))
}

/// Whether the form can create a poll: a question and two answers.
pub fn can_create(question: &str, answers: &[String]) -> bool {
    !question.trim().is_empty()
        && answers.iter().filter(|a| !a.trim().is_empty()).count() >= MIN_ANSWERS
}
