use freya::prelude::*;

use crate::Route;
use crate::app::navigation::push;
use crate::ui::components::{ListItem, TopAppBar, TopAppBarTitle};
use crate::ui::pages::home::room_list_model::{Mailbox, RoomFilter, visible_rooms};
use crate::utils::{room_list, use_app_colors, use_watch};

/// Android "More" tab: the places that are not the inbox.
#[derive(PartialEq)]
pub struct MorePage;

impl Component for MorePage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let snapshot = use_watch(room_list::receiver());
        let mailbox = use_watch(crate::ROOM_MAILBOX_RX.get().expect("not initialized"));
        let bookmarks = use_watch(crate::BOOKMARKS_RX.get().expect("not initialized"));

        // How many rooms each place holds (all known locally: no wait).
        let rooms_in = |view: Mailbox, filter: RoomFilter| {
            visible_rooms(&snapshot.read().rooms, view, &filter, &mailbox.read(), None).len()
        };
        let recontact = rooms_in(Mailbox::Recontact, RoomFilter::All);
        let archived = rooms_in(Mailbox::Archived, RoomFilter::All);
        let low_priority = rooms_in(Mailbox::Inbox, RoomFilter::LowPriority);
        let saved: usize = bookmarks.read().lists.iter().map(|l| l.entries.len()).sum();

        let row = |icon: bytes::Bytes, title: &str, subtitle: &str, count: usize, route: Route| {
            let mut item = ListItem::new(title)
                .icon(icon, c.on_surface_variant)
                .supporting(subtitle)
                .chevron()
                .on_press(move |_| push(route.clone()));
            if count > 0 {
                item = item.trailing(
                    label()
                        .text(crate::utils::count_label(count as u64))
                        .font_size(14.)
                        .color(c.on_surface_variant),
                );
            }
            item
        };

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar {
                title: TopAppBarTitle::Text("More".to_string()),
                on_back: None,
                actions: vec![],
            })
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(
                        rect()
                            .vertical()
                            .width(Size::fill())
                            .padding(Gaps::new(8., 0., 8., 0.))
                            .child(row(
                                freya_icons::lucide::heart(),
                                "Reactions",
                                "Reactions to your messages",
                                0,
                                Route::ReactionsPage,
                            ))
                            .child(row(
                                freya_icons::lucide::bookmark(),
                                "Bookmarks",
                                "Messages you saved",
                                saved,
                                Route::BookmarksPage,
                            ))
                            .child(row(
                                freya_icons::lucide::user_check(),
                                "Recontact",
                                "Rooms to get back to",
                                recontact,
                                Route::RecontactPage,
                            ))
                            .child(row(
                                freya_icons::lucide::archive(),
                                "Archived",
                                "Rooms you are done with",
                                archived,
                                Route::ArchivedPage,
                            ))
                            .child(row(
                                freya_icons::lucide::arrow_down_to_line(),
                                "Low priority",
                                "Rooms you moved down",
                                low_priority,
                                Route::LowPriorityPage,
                            ))
                            .child(
                                rect()
                                    .width(Size::fill())
                                    .height(Size::px(1.))
                                    .margin(Gaps::new(8., 0., 8., 0.))
                                    .background(c.outline_variant_light),
                            )
                            .child(row(
                                freya_icons::lucide::settings(),
                                "Settings",
                                "Account, notifications, appearance",
                                0,
                                Route::Settings,
                            )),
                    ),
            )
    }
}
