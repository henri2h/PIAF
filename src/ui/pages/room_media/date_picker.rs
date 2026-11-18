use std::rc::Rc;

use freya::prelude::*;

use super::grid_layout::months;
use super::media_grid::GridRow;
use crate::ui::components::{IconButton, ListItem, adaptive_sheet};
use crate::utils::use_app_colors;

const MAX_LIST_H: f32 = 360.;
const ITEM_H: f32 = 56.;

/// Months and days that have images in the loaded history; picking one jumps
/// the grid there. Older history isn't listed until it is loaded.
#[derive(Clone)]
pub(super) struct DatePicker {
    pub rows: Rc<Vec<GridRow>>,
    /// Older history may still be loaded.
    pub can_load_more: bool,
    /// A day (`YYYY-MM-DD`) or month (`YYYY-MM`) to scroll to.
    pub on_pick: EventHandler<String>,
    pub on_load_more: EventHandler<()>,
    pub on_close: EventHandler<()>,
}

impl PartialEq for DatePicker {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.rows, &other.rows) && self.can_load_more == other.can_load_more
    }
}

impl Component for DatePicker {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut expanded: State<Option<String>> = use_state(|| None);
        let open = expanded.read().clone();
        let months = months(&self.rows);

        let mut items: Vec<Element> = Vec::new();
        for month in &months {
            let is_open = open.as_deref() == Some(month.key.as_str());
            let (key, pick, toggle) = (month.key.clone(), month.key.clone(), month.key.clone());
            let on_pick = self.on_pick.clone();
            let chevron = IconButton::new(
                if is_open {
                    freya_icons::lucide::chevron_up()
                } else {
                    freya_icons::lucide::chevron_down()
                },
                c.on_surface_variant,
                move |_| {
                    let next = (expanded.peek().as_deref() != Some(toggle.as_str()))
                        .then(|| toggle.clone());
                    expanded.set(next);
                },
            )
            .size(40., 20.);
            items.push(
                rect()
                    .key(format!("m-{key}"))
                    .child(
                        ListItem::new(month.label.clone())
                            .supporting(format!("{} images", month.count))
                            .trailing(chevron)
                            .on_press(move |_| on_pick.call(pick.clone())),
                    )
                    .into_element(),
            );
            if is_open {
                for day in &month.days {
                    let (pick, on_pick) = (day.key.clone(), self.on_pick.clone());
                    items.push(
                        rect()
                            .key(format!("d-{}", day.key))
                            .padding(Gaps::new(0., 0., 0., 24.))
                            .child(
                                ListItem::new(day.label.clone())
                                    .supporting(format!("{} images", day.count))
                                    .on_press(move |_| on_pick.call(pick.clone())),
                            )
                            .into_element(),
                    );
                }
            }
        }
        let height = (items.len() as f32 * ITEM_H).min(MAX_LIST_H);
        let on_close = self.on_close.clone();
        let on_load_more = self.on_load_more.clone();

        adaptive_sheet(
            c,
            Some("Jump to date"),
            move || on_close.call(()),
            [
                label()
                    .text("Only the history loaded so far is listed.")
                    .font_size(13.)
                    .color(c.on_surface_muted)
                    .into_element(),
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::px(height.max(ITEM_H)))
                    .children(items)
                    .into_element(),
            ]
            .into_iter()
            .chain(self.can_load_more.then(|| {
                Button::new()
                    .on_press(move |_| on_load_more.call(()))
                    .child("Load older")
                    .into_element()
            })),
        )
    }
}
