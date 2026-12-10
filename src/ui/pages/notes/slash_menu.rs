//! The "/" menu: a "/" at the start of a line lists blocks to start there
//! (headings, lists, checklist, quote, code, divider, table), narrowed by
//! the word typed after it. A tap, or Enter for the first one, replaces
//! "/word" with the block's markdown.

use freya::prelude::*;

use crate::utils::markdown_edit::{self, Edit};
use crate::utils::use_app_colors;

/// Rows shown before the list scrolls.
const VISIBLE_ROWS: usize = 4;
const ROW_H: f32 = 44.;

pub(super) struct Command {
    name: &'static str,
    /// Also matched by the typed word (besides the name).
    keywords: &'static [&'static str],
    icon: fn() -> Bytes,
    /// The markdown it starts; empty for the table (the sheet opens).
    markdown: &'static str,
    /// Where the cursor goes in `markdown` (bytes).
    caret: usize,
}

impl Command {
    pub(super) fn is_table(&self) -> bool {
        self.markdown.is_empty()
    }

    /// Replaces "/word" (from `slash` to `cursor`) with the block.
    pub(super) fn edit(&self, text: &str, slash: usize, cursor: usize) -> Edit {
        // A divider right under text would make that text a heading.
        if self.markdown == "---\n" && markdown_edit::follows_text(text, slash) {
            return markdown_edit::slash_replace(text, slash, cursor, "\n---\n", 5);
        }
        markdown_edit::slash_replace(text, slash, cursor, self.markdown, self.caret)
    }
}

pub(super) static COMMANDS: &[Command] = &[
    Command {
        name: "Heading 1",
        keywords: &["h1", "title", "heading"],
        icon: freya_icons::lucide::heading_1,
        markdown: "# ",
        caret: 2,
    },
    Command {
        name: "Heading 2",
        keywords: &["h2", "subtitle", "heading"],
        icon: freya_icons::lucide::heading_2,
        markdown: "## ",
        caret: 3,
    },
    Command {
        name: "Heading 3",
        keywords: &["h3", "heading"],
        icon: freya_icons::lucide::heading_3,
        markdown: "### ",
        caret: 4,
    },
    Command {
        name: "Checklist",
        keywords: &["todo", "task", "check", "list"],
        icon: freya_icons::lucide::list_todo,
        markdown: "- [ ] ",
        caret: 6,
    },
    Command {
        name: "Bulleted list",
        keywords: &["bullet", "list", "ul"],
        icon: freya_icons::lucide::list,
        markdown: "- ",
        caret: 2,
    },
    Command {
        name: "Numbered list",
        keywords: &["number", "list", "ol"],
        icon: freya_icons::lucide::list_ordered,
        markdown: "1. ",
        caret: 3,
    },
    Command {
        name: "Quote",
        keywords: &["quote", "blockquote"],
        icon: freya_icons::lucide::text_quote,
        markdown: "> ",
        caret: 2,
    },
    Command {
        name: "Code block",
        keywords: &["code", "pre"],
        icon: freya_icons::lucide::code,
        markdown: "```\n\n```",
        caret: 4,
    },
    Command {
        name: "Divider",
        keywords: &["divider", "hr", "line", "rule", "separator"],
        icon: freya_icons::lucide::minus,
        markdown: "---\n",
        caret: 4,
    },
    Command {
        name: "Table",
        keywords: &["table", "grid"],
        icon: freya_icons::lucide::table,
        markdown: "",
        caret: 0,
    },
];

/// The commands the typed word matches (indices into [`COMMANDS`]).
pub(super) fn matches(query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    COMMANDS
        .iter()
        .enumerate()
        .filter(|(_, command)| {
            command
                .name
                .to_lowercase()
                .split(' ')
                .chain(command.keywords.iter().copied())
                .any(|word| word.starts_with(&query))
        })
        .map(|(i, _)| i)
        .collect()
}

#[derive(PartialEq)]
pub(super) struct SlashMenu {
    /// Indices into [`COMMANDS`], the first one Enter's.
    pub matches: Vec<usize>,
    pub on_pick: EventHandler<usize>,
}

impl Component for SlashMenu {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let rows = self.matches.iter().enumerate().map(|(n, &i)| {
            let command = &COMMANDS[i];
            let on_pick = self.on_pick.clone();
            rect()
                .key(i)
                .horizontal()
                .width(Size::fill())
                .height(Size::px(ROW_H))
                .content(Content::Flex)
                .cross_align(Alignment::Center)
                .padding(Gaps::new(0., 16., 0., 16.))
                .spacing(14.)
                // Enter's.
                .background(if n == 0 {
                    c.surface_container_high
                } else {
                    c.surface_container
                })
                .on_press(move |_| on_pick.call(i))
                .child(
                    SvgViewer::new((command.icon)())
                        .width(Size::px(18.))
                        .height(Size::px(18.))
                        .color(c.on_surface_variant),
                )
                .child(
                    label()
                        .width(Size::flex(1.))
                        .text(command.name)
                        .font_size(15.)
                        .color(c.on_surface),
                )
                .child(
                    label()
                        .text(if command.is_table() {
                            "grid"
                        } else {
                            command.markdown.lines().next().unwrap_or("")
                        })
                        .font_size(13.)
                        .font_family("monospace")
                        .color(c.on_surface_muted),
                )
                .into_element()
        });
        let height = ROW_H * self.matches.len().min(VISIBLE_ROWS) as f32
            // A peek at the next row: there is more.
            + if self.matches.len() > VISIBLE_ROWS { ROW_H / 2. } else { 0. };
        rect()
            .width(Size::fill())
            .background(c.surface_container)
            .border(Border::new().fill(c.outline_variant).width(BorderWidth {
                top: 1.,
                ..Default::default()
            }))
            .child(
                ScrollView::new()
                    // The editor keeps the focus: the menu shows only while
                    // it has it, and the keyboard stays up.
                    .focus_on_drag(false)
                    .width(Size::fill())
                    .height(Size::px(height))
                    .child(rect().vertical().width(Size::fill()).children(rows)),
            )
    }
}
