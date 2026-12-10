//! Every emoji, by category or searched by name: reactions beyond the quick
//! ones, and the desktop composer's emoji button. A bottom sheet on Android,
//! a popup elsewhere.

use std::sync::Mutex;

use emojis::{Emoji, Group, UnicodeVersion};
use freya::prelude::*;

use crate::app::navigation::{Back, use_back_handler};
use crate::ui::components::{Chip, HoverableExt, SearchBox, adaptive_sheet};
use crate::utils::use_app_colors;

const COLUMNS: usize = 8;
const CELL: f32 = 44.;
const GRID_HEIGHT: f32 = 320.;
const RECENT_MAX: usize = 24;
/// Newer emojis may be missing from the system's font (tofu).
const NEWEST: UnicodeVersion = UnicodeVersion::new(15, 0);

/// Picked during this run, newest first.
static RECENT: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn remember(emoji: &str) {
    let mut recent = RECENT.lock().unwrap();
    recent.retain(|e| e != emoji);
    recent.insert(0, emoji.to_string());
    recent.truncate(RECENT_MAX);
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Recent,
    Group(Group),
}

fn group_label(group: Group) -> &'static str {
    match group {
        Group::SmileysAndEmotion => "😀",
        Group::PeopleAndBody => "👋",
        Group::AnimalsAndNature => "🐻",
        Group::FoodAndDrink => "🍔",
        Group::TravelAndPlaces => "✈️",
        Group::Activities => "⚽",
        Group::Objects => "💡",
        Group::Symbols => "❤️",
        Group::Flags => "🏁",
    }
}

fn shown(emoji: &&'static Emoji) -> bool {
    emoji.unicode_version() <= NEWEST
}

/// What the grid shows: a search (names and shortcodes), else the tab.
fn listed(tab: Tab, query: &str) -> Vec<String> {
    let query = query.trim().to_lowercase();
    if !query.is_empty() {
        return emojis::iter()
            .filter(shown)
            .filter(|e| e.name().contains(&query) || e.shortcodes().any(|s| s.contains(&query)))
            .map(|e| e.as_str().to_string())
            .collect();
    }
    match tab {
        Tab::Recent => {
            let recent = RECENT.lock().unwrap().clone();
            if recent.is_empty() {
                ["👍", "❤️", "😂", "😮", "😢", "🎉", "🙏", "🔥"]
                    .map(String::from)
                    .to_vec()
            } else {
                recent
            }
        }
        Tab::Group(group) => group
            .emojis()
            .filter(shown)
            .map(|e| e.as_str().to_string())
            .collect(),
    }
}

#[derive(PartialEq)]
pub struct EmojiPicker {
    pub title: &'static str,
    pub on_pick: EventHandler<String>,
    pub on_close: EventHandler<()>,
}

impl Component for EmojiPicker {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        // The back gesture closes the picker, not the page under it.
        let on_back = self.on_close.clone();
        use_back_handler(move |back| {
            if back == Back::Handle {
                on_back.call(());
            }
            true
        });
        let query = use_state(String::new);
        let mut query = query;
        let mut tab = use_state(|| Tab::Recent);
        // A tab shows its emojis: it ends a search.
        let mut select = move |t: Tab| {
            tab.set(t);
            if !query.peek().is_empty() {
                query.set(String::new());
            }
        };

        let current = *tab.read();
        let emojis = listed(current, &query.read());

        let mut tabs = rect().horizontal().spacing(4.).child(Chip::new(
            "🕘",
            current == Tab::Recent,
            move |_| select(Tab::Recent),
        ));
        for group in Group::iter() {
            tabs = tabs.child(Chip::new(
                group_label(group),
                current == Tab::Group(group),
                move |_| select(Tab::Group(group)),
            ));
        }

        let rows = emojis.len().div_ceil(COLUMNS);
        let on_pick = self.on_pick.clone();
        let grid = if emojis.is_empty() {
            rect()
                .width(Size::fill())
                .height(Size::px(GRID_HEIGHT))
                .center()
                .child(
                    label()
                        .text("No emoji found")
                        .font_size(14.)
                        .color(c.on_surface_variant),
                )
                .into_element()
        } else {
            VirtualScrollView::new_with_data(emojis, move |item, emojis| {
                let start = item.index * COLUMNS;
                let cells = emojis
                    .iter()
                    .skip(start)
                    .take(COLUMNS)
                    .cloned()
                    .collect::<Vec<_>>();
                // A short last row keeps its cells' width.
                let missing = COLUMNS - cells.len();
                let on_pick = on_pick.clone();
                rect()
                    .key(start)
                    .horizontal()
                    .width(Size::fill())
                    .height(Size::px(CELL))
                    .content(Content::Flex)
                    .children(cells.into_iter().map(|emoji| {
                        let on_pick = on_pick.clone();
                        let picked = emoji.clone();
                        rect()
                            .width(Size::flex(1.))
                            .height(Size::px(CELL))
                            .center()
                            .child(
                                rect()
                                    .width(Size::px(CELL))
                                    .height(Size::px(CELL))
                                    .center()
                                    .on_press(move |_| {
                                        remember(&picked);
                                        on_pick.call(picked.clone());
                                    })
                                    .child(label().text(emoji).font_size(26.))
                                    .hoverable(Size::px(CELL), Size::px(CELL), CELL / 2.),
                            )
                            .into_element()
                    }))
                    .children((0..missing).map(|_| rect().width(Size::flex(1.)).into_element()))
                    .into_element()
            })
            .length(rows)
            .item_size(ItemSize::Fixed(CELL))
            .width(Size::fill())
            .height(Size::px(GRID_HEIGHT))
            .into_element()
        };

        let on_close = self.on_close.clone();
        adaptive_sheet(
            c,
            Some(self.title),
            move || on_close.call(()),
            [
                rect()
                    .width(Size::fill())
                    .padding(Gaps::new(0., 16., 8., 16.))
                    .child(SearchBox {
                        value: query,
                        placeholder: "Search emoji",
                        auto_focus: false,
                    })
                    .into_element(),
                rect()
                    .width(Size::fill())
                    .height(Size::px(44.))
                    .padding(Gaps::new(0., 12., 0., 12.))
                    .main_align(Alignment::Center)
                    .child(
                        ScrollView::new()
                            .direction(Direction::Horizontal)
                            .show_scrollbar(false)
                            .width(Size::fill())
                            .height(Size::auto())
                            .child(tabs),
                    )
                    .into_element(),
                rect()
                    .width(Size::fill())
                    .padding(Gaps::new(4., 8., 8., 8.))
                    .child(grid)
                    .into_element(),
            ],
        )
    }
}
