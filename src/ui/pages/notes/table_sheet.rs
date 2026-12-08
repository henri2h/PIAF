//! Editing a note's table as a grid: a field per cell, rows and columns
//! added and removed with buttons. What it writes back is markdown
//! (`markdown_edit::write_table`): nobody types pipes.

use std::collections::HashMap;

use freya::prelude::*;

use crate::app::navigation::{Back, use_back_handler};
use crate::ui::components::{IconButton, TextBox, TextKind, adaptive_sheet, dialog_button};
use crate::utils::const_values::AppColors;
use crate::utils::insets::use_insets;
use crate::utils::markdown_edit::Table;
use crate::utils::use_app_colors;

/// A cell's width, and the grid's height before it scrolls.
const CELL_W: f32 = 150.;
const GRID_MAX_H: f32 = 340.;
/// While the keyboard is up: the sheet must fit above it.
const GRID_MAX_H_TYPING: f32 = 200.;
const ROW_H: f32 = 52.;
const MAX_COLS: usize = 8;
const MAX_ROWS: usize = 60;
/// A remove button's size (also its empty spot's).
const REMOVE_W: f32 = 32.;

/// Rows and columns have stable ids: cells are keyed by them, so removing a
/// row doesn't hand its neighbours' fields to each other.
type Cells = State<HashMap<(u64, u64), String>>;

#[derive(PartialEq)]
pub(super) struct TableSheet {
    /// What it opens with: the table at the cursor, or an empty one.
    pub table: Table,
    /// Editing a table of the note (it can be deleted), not adding one.
    pub existing: bool,
    /// The table to write (a blank one removes it).
    pub on_done: EventHandler<Table>,
    pub on_close: EventHandler<()>,
}

impl Component for TableSheet {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let initial = self.table.clone();
        let mut rows = use_state(|| (0..initial.rows.len() as u64).collect::<Vec<_>>());
        let mut cols = use_state(|| (0..initial.columns() as u64).collect::<Vec<_>>());
        let cells: Cells = use_state(|| {
            let mut cells = HashMap::new();
            for (r, row) in initial.rows.iter().enumerate() {
                for (col, text) in row.iter().enumerate() {
                    cells.insert((r as u64, col as u64), text.clone());
                }
            }
            cells
        });
        let mut next_id = use_state(|| initial.rows.len().max(initial.columns()) as u64);
        // Its fields go with it: so does the keyboard.
        use_drop(crate::utils::ime::dismiss);
        // The sheet sits above the keyboard: re-placed as it opens and closes.
        let typing = use_insets().read().ime > 0.;
        let on_close = self.on_close.clone();

        let collect = move || Table {
            rows: rows
                .peek()
                .iter()
                .map(|r| {
                    cols.peek()
                        .iter()
                        .map(|col| cells.peek().get(&(*r, *col)).cloned().unwrap_or_default())
                        .collect()
                })
                .collect(),
        };
        // Back, a swipe down, a tap outside: what was typed is kept (only
        // Cancel drops it). Unchanged, nothing is written.
        let keep = {
            let (on_done, on_close) = (self.on_done.clone(), on_close.clone());
            move || {
                let table = collect();
                if table == initial {
                    on_close.call(());
                } else {
                    on_done.call(table);
                }
            }
        };
        use_back_handler({
            let keep = keep.clone();
            move |back| {
                if back == Back::Handle {
                    keep();
                }
                true
            }
        });

        let row_ids = rows.read().clone();
        let col_ids = cols.read().clone();
        let (row_count, col_count) = (row_ids.len(), col_ids.len());

        // Over each column: its remove button (after the rows' own).
        let column_bar = rect()
            .horizontal()
            .spacing(6.)
            .child(rect().key("rows").width(Size::px(REMOVE_W)))
            .children(col_ids.iter().map(|&col| {
                rect()
                    .key(col)
                    .width(Size::px(CELL_W))
                    .main_align(Alignment::Center)
                    .cross_align(Alignment::Center)
                    .child(remove_button(
                        "Remove this column",
                        col_count > 1,
                        c,
                        move || cols.write().retain(|id| *id != col),
                    ))
                    .into_element()
            }));
        let grid_rows = row_ids.iter().enumerate().map(|(n, &row)| {
            let header = n == 0;
            rect()
                .key(row)
                .horizontal()
                .cross_align(Alignment::Center)
                .spacing(6.)
                // First: in view however wide the table is. The header
                // stays: a table has one.
                .child(rect().key("remove").child(remove_button(
                    "Remove this row",
                    !header && row_count > 2,
                    c,
                    move || rows.write().retain(|id| *id != row),
                )))
                .children(col_ids.iter().map(|&col| {
                    rect()
                        .key(col)
                        .width(Size::px(CELL_W))
                        .child(CellField {
                            key: (row, col),
                            cells,
                            header,
                        })
                        .into_element()
                }))
                .into_element()
        });
        let grid = rect()
            .vertical()
            .spacing(6.)
            .padding(Gaps::new(0., 0., 4., 0.))
            .child(column_bar)
            .children(grid_rows);
        let grid_h = ((row_count as f32 + 0.7) * ROW_H).min(if typing {
            GRID_MAX_H_TYPING
        } else {
            GRID_MAX_H
        });

        let add_row = (row_count < MAX_ROWS).then(|| {
            add_button("Row", c, move || {
                let id = *next_id.peek();
                next_id.set(id + 1);
                rows.write().push(id);
            })
        });
        let add_column = (col_count < MAX_COLS).then(|| {
            add_button("Column", c, move || {
                let id = *next_id.peek();
                next_id.set(id + 1);
                cols.write().push(id);
            })
        });

        let delete = self.existing.then(|| {
            let on_done = self.on_done.clone();
            dialog_button(
                "Delete table",
                None,
                c.error,
                EventHandler::new(move |_| {
                    on_done.call(Table::default());
                }),
            )
        });
        let done = {
            let on_done = self.on_done.clone();
            EventHandler::new(move |_| on_done.call(collect()))
        };
        let buttons = rect()
            .horizontal()
            .width(Size::fill())
            .content(Content::Flex)
            .cross_align(Alignment::Center)
            .spacing(8.)
            .maybe_child(delete)
            .child(rect().width(Size::flex(1.)))
            .child(dialog_button(
                "Cancel",
                None,
                c.primary,
                EventHandler::new({
                    let on_close = on_close.clone();
                    move |_| on_close.call(())
                }),
            ))
            .child(dialog_button("Done", Some(c.primary), c.on_primary, done));

        let body = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(4., 16., 12., 16.))
            .spacing(10.)
            .child(
                label()
                    .text("The first row is the header.")
                    .font_size(13.)
                    .color(c.on_surface_variant),
            )
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::px(grid_h))
                    .child(
                        ScrollView::new()
                            .direction(Direction::Horizontal)
                            .width(Size::fill())
                            .height(Size::auto())
                            .child(grid),
                    ),
            )
            .child(
                rect()
                    .horizontal()
                    .spacing(8.)
                    .maybe_child(add_row)
                    .maybe_child(add_column),
            )
            .child(buttons)
            .into_element();

        let title = if self.existing {
            "Edit table"
        } else {
            "New table"
        };
        adaptive_sheet(c, Some(title), keep, [body])
    }
}

/// One cell's field, kept in sync with `cells[key]`.
#[derive(PartialEq)]
struct CellField {
    key: (u64, u64),
    cells: Cells,
    header: bool,
}

impl Component for CellField {
    fn render(&self) -> impl IntoElement {
        let cells = self.cells;
        let key = self.key;
        let text = use_state(|| cells.peek().get(&key).cloned().unwrap_or_default());
        use_side_effect(move || {
            let value = text.read().clone();
            let mut cells = cells.write_unchecked();
            if cells.get(&key) != Some(&value) {
                cells.insert(key, value);
            }
        });
        TextBox {
            value: text,
            placeholder: if self.header { "Header" } else { "" },
            kind: TextKind::Plain,
            auto_focus: false,
            icon: None,
            on_submit: None,
        }
    }
}

/// A small remove button; an empty spot of the same size when not offered,
/// so the grid stays aligned.
fn remove_button(
    tooltip: &'static str,
    shown: bool,
    c: AppColors,
    mut on_press: impl FnMut() + 'static,
) -> Element {
    if !shown {
        return rect()
            .width(Size::px(REMOVE_W))
            .height(Size::px(REMOVE_W))
            .into_element();
    }
    IconButton::new(
        freya_icons::lucide::circle_minus(),
        c.on_surface_variant,
        move |_| on_press(),
    )
    .tooltip(tooltip)
    .size(REMOVE_W, 16.)
    .into_element()
}

/// "+ Row" / "+ Column".
fn add_button(text: &'static str, c: AppColors, mut on_press: impl FnMut() + 'static) -> Element {
    rect()
        .horizontal()
        .cross_align(Alignment::Center)
        .spacing(6.)
        .height(Size::px(36.))
        .padding(Gaps::new(0., 14., 0., 10.))
        .corner_radius(18.)
        .border(Border::new().fill(c.outline_variant).width(1.))
        .on_press(move |_| on_press())
        .child(
            SvgViewer::new(freya_icons::lucide::plus())
                .width(Size::px(16.))
                .height(Size::px(16.))
                .color(c.primary),
        )
        .child(
            label()
                .text(text)
                .font_size(14.)
                .font_weight(FontWeight::MEDIUM)
                .color(c.primary),
        )
        .into_element()
}
