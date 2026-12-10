//! Settings › Appearance › Chat list: what swiping a chat row right and left
//! does (Android; desktop rows show hover buttons instead).

use freya::prelude::*;

use crate::app::navigation::{Back, use_back_handler};
use crate::ui::components::{ListItem, adaptive_sheet};
use crate::utils::const_values::AppColors;
use crate::utils::swipe_actions::{self, Side, SwipeAction};

/// The section's state, owned by the page: its sheet must sit outside the
/// page's scroll view, which would clip it.
#[derive(Clone, Copy)]
pub(super) struct SwipeSettings {
    /// The side being chosen (its sheet open).
    picking: State<Option<Side>>,
}

pub(super) fn use_swipe_settings() -> SwipeSettings {
    let picking = use_state(|| None::<Side>);
    use_back_handler(move |back| {
        let open = picking.peek().is_some();
        if open && back == Back::Handle {
            let mut picking = picking;
            picking.set(None);
        }
        open
    });
    SwipeSettings { picking }
}

impl SwipeSettings {
    /// The section: a row per side, with its current action.
    pub fn rows(self, c: AppColors) -> Element {
        let mut picking = self.picking;
        let row = move |side: Side| {
            let icon = match side {
                Side::Right => freya_icons::lucide::arrow_right(),
                Side::Left => freya_icons::lucide::arrow_left(),
            };
            ListItem::new(side.label())
                .icon(icon, c.on_surface_variant)
                .supporting(swipe_actions::get(side).label())
                .chevron()
                .on_press(move |_| picking.set(Some(side)))
                .into_element()
        };
        rect()
            .vertical()
            .width(Size::fill())
            .child(super::section_label("Chat list", c))
            .child(row(Side::Right))
            .child(row(Side::Left))
            .into_element()
    }

    /// The open side's choices. Choosing closes it, which re-renders the
    /// page: the rows read the new preference.
    pub fn sheet(self, c: AppColors) -> Option<Element> {
        let mut picking = self.picking;
        let side = (*picking.read())?;
        let current = swipe_actions::get(side);
        let options = SwipeAction::ALL.into_iter().map(move |action| {
            let mut item = ListItem::new(action.label());
            if action == current {
                item = item.trailing(
                    SvgViewer::new(freya_icons::lucide::check())
                        .width(Size::px(20.))
                        .height(Size::px(20.))
                        .color(c.primary),
                );
            }
            item.on_press(move |_| {
                swipe_actions::set(side, action);
                picking.set(None);
            })
            .into_element()
        });
        Some(adaptive_sheet(
            c,
            Some(side.label()),
            move || picking.set(None),
            [rect()
                .vertical()
                .width(Size::fill())
                .padding(Gaps::new(0., 0., 12., 0.))
                .children(options)
                .into_element()],
        ))
    }
}
