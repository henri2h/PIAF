//! Editing a note's table as a grid: a field per cell, rows and columns
//! added and removed with buttons. What it writes back is markdown
//! (`markdown_edit::write_table`): nobody types pipes. The keyboard's Next
//! key (Enter on desktop) goes on to the next cell, past the last one to a
//! new row.

use std::collections::HashMap;

use freya::prelude::*;

use crate::app::navigation::{Back, use_back_handler};
use crate::ui::components::{IconButton, SearchField, TextKind, adaptive_sheet, dialog_button};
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
/// A grid row's height and the gap under it; the column bar's (with its gap).
const ROW_PITCH: f32 = 50.;
const BAR_H: f32 = REMOVE_W + 6.;
const MAX_COLS: usize = 8;
const MAX_ROWS: usize = 60;
/// A remove button's size (also its empty spot's).
const REMOVE_W: f32 = 32.;

/// Rows and columns have stable ids: cells are keyed by them, so removing a
/// row doesn't hand its neighbours' fields to each other.
type Cells = State<HashMap<(u64, u64), String>>;
/// A cell, by its row's and column's ids.
type CellKey = (u64, u64);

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
        // The cell to focus next (its field takes it and clears it).
        let mut focus_cell: State<Option<CellKey>> = use_state(|| None);
        let mut vscroll = use_scroll_controller(ScrollConfig::default);
        let mut hscroll = use_scroll_controller(ScrollConfig::default);
        let mut view_w = use_state(|| 0f32);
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
        let grid_h = ((row_count as f32 + 0.7) * ROW_H).min(if typing {
            GRID_MAX_H_TYPING
        } else {
            GRID_MAX_H
        });
        // Next: the cell on the right, else the next row's first, else a new
        // row; scrolled into view.
        let on_next = EventHandler::new(move |(row, col): CellKey| {
            let row_ids = rows.peek().clone();
            let col_ids = cols.peek().clone();
            let (Some(r), Some(col)) = (
                row_ids.iter().position(|id| *id == row),
                col_ids.iter().position(|id| *id == col),
            ) else {
                return;
            };
            let (r, col) = if col + 1 < col_ids.len() {
                (r, col + 1)
            } else if r + 1 < row_ids.len() {
                (r + 1, 0)
            } else if row_ids.len() < MAX_ROWS {
                let id = *next_id.peek();
                next_id.set(id + 1);
                rows.write().push(id);
                (r + 1, 0)
            } else {
                crate::utils::ime::dismiss();
                return;
            };
            let row_id = rows.peek()[r];
            focus_cell.set(Some((row_id, col_ids[col])));
            let top = BAR_H + r as f32 * ROW_PITCH;
            let (_, y) = Into::<(f64, f64)>::into(vscroll);
            let y = y as f32;
            if top < y {
                vscroll.scroll_to_y(f64::from(top));
            } else if top + ROW_PITCH > y + grid_h {
                vscroll.scroll_to_y(f64::from(top + ROW_PITCH - grid_h));
            }
            // The rows' remove buttons scroll too: the cell goes right of one.
            let left = REMOVE_W + 6. + col as f32 * (CELL_W + 6.);
            let (x, _) = Into::<(f64, f64)>::into(hscroll);
            let (x, width) = (x as f32, *view_w.peek());
            if left < x + REMOVE_W {
                hscroll.scroll_to_x(f64::from((left - REMOVE_W - 6.).max(0.)));
            } else if width > 0. && left + CELL_W > x + width {
                hscroll.scroll_to_x(f64::from(left + CELL_W - width));
            }
        });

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
                            focus_cell,
                            on_next: on_next.clone(),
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
                ScrollView::new_controlled(vscroll)
                    .width(Size::fill())
                    .height(Size::px(grid_h))
                    .child(
                        ScrollView::new_controlled(hscroll)
                            .direction(Direction::Horizontal)
                            .on_sized(move |e: Event<SizedEventData>| {
                                view_w.set_if_modified(e.area.width());
                            })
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

/// One cell's field, kept in sync with `cells[key]`. Next (Enter) calls
/// `on_next`; the field focuses itself when `focus_cell` names it.
#[derive(PartialEq)]
struct CellField {
    key: CellKey,
    cells: Cells,
    header: bool,
    focus_cell: State<Option<CellKey>>,
    on_next: EventHandler<CellKey>,
}

impl Component for CellField {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let cells = self.cells;
        let key = self.key;
        let mut focus_cell = self.focus_cell;
        let text = use_state(|| cells.peek().get(&key).cloned().unwrap_or_default());
        let a11y_id = use_a11y();
        let dismiss = use_state(|| false);
        use_side_effect(move || {
            let value = text.read().clone();
            let mut cells = cells.write_unchecked();
            if cells.get(&key) != Some(&value) {
                cells.insert(key, value);
            }
        });
        use_side_effect(move || {
            if *focus_cell.read() == Some(key) {
                focus_cell.set(None);
                a11y_id.request_focus();
            }
        });
        let placeholder = if self.header { "Header" } else { "" };
        let on_next = self.on_next.clone();
        let on_submit = EventHandler::new(move |_: String| on_next.call(key));
        if !cfg!(target_os = "android") {
            return Input::new(text)
                .placeholder(placeholder)
                .a11y_id(a11y_id)
                .width(Size::fill())
                .on_submit(on_submit)
                .theme_colors(InputColorsThemePartial {
                    background: Some(Preference::Specific(Color::from(c.surface_container))),
                    focus_background: Some(Preference::Specific(Color::from(c.surface_container))),
                    border_fill: Some(Preference::Specific(Color::TRANSPARENT)),
                    focus_border_fill: Some(Preference::Specific(Color::from(c.primary))),
                    ..Default::default()
                })
                .theme_layout(InputLayoutThemePartial {
                    corner_radius: Some(Preference::Specific(CornerRadius::new_all(8.))),
                    padding: Some(Preference::Specific(Gaps::new(10., 12., 10., 12.))),
                })
                .into_element();
        }
        // `TextBox`'s look, with the Next key.
        rect()
            .horizontal()
            .width(Size::fill())
            .min_height(Size::px(44.))
            .padding(Gaps::new(10., 2., 10., 12.))
            .content(Content::Flex)
            .cross_align(Alignment::Center)
            .corner_radius(8.)
            .background(c.surface_container)
            .child(SearchField {
                value: text,
                placeholder,
                kind: TextKind::Plain,
                wrap: true,
                on_submit,
                dismiss,
                auto_focus: false,
                font_size: 16.,
                a11y_id: Some(a11y_id),
                next: true,
            })
            .into_element()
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
