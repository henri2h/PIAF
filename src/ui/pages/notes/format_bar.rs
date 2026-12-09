//! A note's formatting bar, under the text (above the keyboard on Android):
//! undo / redo, headings, bold, italic, underline, strikethrough, lists, checklist, quote,
//! code and tables. What applies at the cursor is highlighted, so it is clear
//! what is being typed. Tables are edited in a sheet (`TableSheet`): the
//! table button opens it, and so does "Edit table", first in a table.

use freya::prelude::*;
use freya::text_edit::*;

use crate::ui::components::IconButton;
use crate::utils::markdown_edit::{self, Block, Edit, Inline, LineFormat};
use crate::utils::use_app_colors;

#[derive(PartialEq)]
pub(super) struct FormatBar {
    pub editable: UseEditable,
    /// Applies an edit to the editor (and gives it the focus back).
    pub apply: EventHandler<Edit>,
    /// Opens the table sheet: the table at the cursor, else a new one.
    pub open_table: EventHandler<()>,
    /// Undo (`true`) or redo this device's edits.
    pub on_history: EventHandler<bool>,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// What a button does to the editor's text and selection.
#[derive(Clone, Copy)]
enum Action {
    Inline(Inline),
    Line(LineFormat),
}

impl Action {
    fn edit(self, text: &str, selection: (usize, usize)) -> Edit {
        match self {
            Action::Inline(kind) => markdown_edit::toggle_inline(text, selection, kind),
            Action::Line(format) => markdown_edit::toggle_line(text, selection, format),
        }
    }
}

/// The editor's selection as (anchor, head).
pub(super) fn selection_of(editor: &RopeEditor) -> (usize, usize) {
    match editor.selection() {
        TextSelection::Cursor(pos) => (*pos, *pos),
        TextSelection::Range { from, to } => (*from, *to),
    }
}

impl Component for FormatBar {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let editable = self.editable;
        let active = {
            let editor = editable.editor().read();
            markdown_edit::active(&editor.rope().to_string(), selection_of(&editor).1)
        };
        let in_table = active.block == Block::Table;

        let button = |icon: Bytes, tooltip: &'static str, on: bool, action: Action| {
            let apply = self.apply.clone();
            let mut button = IconButton::new(
                icon,
                if on {
                    c.on_primary_container
                } else {
                    c.on_surface_variant
                },
                move |_| {
                    let edit = {
                        let editor = editable.editor().peek();
                        action.edit(&editor.rope().to_string(), selection_of(&editor))
                    };
                    apply.call(edit);
                },
            )
            .tooltip(tooltip)
            .size(38., 18.);
            if on {
                button = button.background(c.primary_container);
            }
            button.into_element()
        };
        let divider = || {
            rect()
                .width(Size::px(1.))
                .height(Size::px(20.))
                .margin(Gaps::new(0., 4., 0., 4.))
                .background(c.outline_variant)
                .into_element()
        };
        let history = |icon: Bytes, tooltip: &'static str, enabled: bool, undo: bool| {
            let on_history = self.on_history.clone();
            IconButton::new(
                icon,
                if enabled {
                    c.on_surface_variant
                } else {
                    c.on_surface_faint
                },
                move |_| {
                    if enabled {
                        on_history.call(undo)
                    }
                },
            )
            .tooltip(tooltip)
            .size(38., 18.)
            .into_element()
        };
        let heading = matches!(active.block, Block::Heading(_));
        let mut items = vec![
            history(
                freya_icons::lucide::undo_2(),
                "Undo (Ctrl+Z)",
                self.can_undo,
                true,
            ),
            history(
                freya_icons::lucide::redo_2(),
                "Redo (Ctrl+Shift+Z)",
                self.can_redo,
                false,
            ),
            divider(),
            button(
                freya_icons::lucide::heading(),
                "Heading (again: smaller, then none)",
                heading,
                Action::Line(LineFormat::Heading),
            ),
            button(
                freya_icons::lucide::bold(),
                "Bold (Ctrl+B)",
                active.has(Inline::Bold),
                Action::Inline(Inline::Bold),
            ),
            button(
                freya_icons::lucide::italic(),
                "Italic (Ctrl+I)",
                active.has(Inline::Italic),
                Action::Inline(Inline::Italic),
            ),
            button(
                freya_icons::lucide::underline(),
                "Underline (Ctrl+U)",
                active.has(Inline::Underline),
                Action::Inline(Inline::Underline),
            ),
            button(
                freya_icons::lucide::strikethrough(),
                "Strikethrough",
                active.has(Inline::Strike),
                Action::Inline(Inline::Strike),
            ),
            divider(),
            button(
                freya_icons::lucide::list(),
                "Bulleted list",
                active.block == Block::Bullet,
                Action::Line(LineFormat::Bullet),
            ),
            button(
                freya_icons::lucide::list_ordered(),
                "Numbered list",
                active.block == Block::Numbered,
                Action::Line(LineFormat::Numbered),
            ),
            button(
                freya_icons::lucide::list_todo(),
                "Checklist (again: check, then none)",
                matches!(active.block, Block::Task(_)),
                Action::Line(LineFormat::Task),
            ),
            button(
                freya_icons::lucide::text_quote(),
                "Quote",
                active.block == Block::Quote,
                Action::Line(LineFormat::Quote),
            ),
            button(
                freya_icons::lucide::code(),
                "Code",
                active.has(Inline::Code),
                Action::Inline(Inline::Code),
            ),
            divider(),
            {
                let open_table = self.open_table.clone();
                IconButton::new(
                    freya_icons::lucide::table(),
                    c.on_surface_variant,
                    move |_| open_table.call(()),
                )
                .tooltip("Table")
                .size(38., 18.)
                .into_element()
            },
        ];
        // In a table, editing it comes first, named: it is what is needed
        // there, and the bar scrolls.
        if in_table {
            let open_table = self.open_table.clone();
            let edit = rect()
                .horizontal()
                .cross_align(Alignment::Center)
                .spacing(6.)
                .height(Size::px(34.))
                .padding(Gaps::new(0., 14., 0., 12.))
                .margin(Gaps::new(0., 4., 0., 0.))
                .corner_radius(17.)
                .background(c.primary_container)
                .on_press(move |_| open_table.call(()))
                .child(
                    SvgViewer::new(freya_icons::lucide::table())
                        .width(Size::px(16.))
                        .height(Size::px(16.))
                        .color(c.on_primary_container),
                )
                .child(
                    label()
                        .text("Edit table")
                        .font_size(14.)
                        .font_weight(FontWeight::MEDIUM)
                        .color(c.on_primary_container),
                )
                .into_element();
            // After undo / redo.
            items.splice(3..3, [edit, divider()]);
        }

        rect()
            .width(Size::fill())
            .background(c.surface_container)
            .child(
                ScrollView::new()
                    .direction(Direction::Horizontal)
                    .width(Size::fill())
                    .height(Size::auto())
                    .show_scrollbar(false)
                    .child(
                        rect()
                            .horizontal()
                            .cross_align(Alignment::Center)
                            .padding(Gaps::new(4., 8., 4., 8.))
                            .spacing(2.)
                            .children(items),
                    ),
            )
    }
}
