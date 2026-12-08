//! A table in the note's editor, drawn as a grid (header, cells, borders)
//! instead of its markdown lines; a tap opens the table sheet. Its lines are
//! shown as text only while the cursor is in them (keyboard navigation).

use freya::prelude::*;

use crate::utils::markdown_edit::{self, Table};
use crate::utils::use_app_colors;

#[derive(PartialEq)]
pub(super) struct TableCard {
    pub table: Table,
    pub on_press: EventHandler<()>,
}

impl Component for TableCard {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let on_press = self.on_press.clone();
        let rows = self.table.rows.iter().enumerate().map(|(n, row)| {
            let header = n == 0;
            rect()
                .horizontal()
                .width(Size::fill())
                .content(Content::Flex)
                .background(if header {
                    c.surface_container
                } else {
                    c.surface
                })
                // A line between rows.
                .border(Border::new().fill(c.outline_variant).width(BorderWidth {
                    top: if header { 0. } else { 1. },
                    ..BorderWidth::default()
                }))
                .children(row.iter().enumerate().map(|(col, cell)| {
                    rect()
                        .width(Size::flex(1.))
                        .padding(Gaps::new(8., 10., 8., 10.))
                        .border(Border::new().fill(c.outline_variant).width(BorderWidth {
                            left: if col == 0 { 0. } else { 1. },
                            ..BorderWidth::default()
                        }))
                        .child(
                            label()
                                // Markers dropped: `**x**` shows as x.
                                .text(markdown_edit::plain(cell))
                                .font_size(15.)
                                .font_weight(if header {
                                    FontWeight::BOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .color(c.on_surface),
                        )
                        .into_element()
                }))
                .into_element()
        });
        rect()
            .width(Size::fill())
            .padding(Gaps::new(6., 0., 6., 0.))
            // Not the editor's: the tap is for the sheet, not the cursor.
            .on_pointer_down(|e: Event<PointerEventData>| e.stop_propagation())
            .on_press(move |_| on_press.call(()))
            .child(
                rect()
                    .vertical()
                    .width(Size::fill())
                    .corner_radius(10.)
                    .overflow(Overflow::Clip)
                    .border(Border::new().fill(c.outline_variant).width(1.))
                    .children(rows),
            )
    }
}
