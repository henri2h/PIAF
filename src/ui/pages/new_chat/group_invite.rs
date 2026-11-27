use freya::prelude::*;

use crate::ui::components::picked_users;

use crate::ui::components::{IconButton, slot};

use crate::{
    Route,
    ui::components::{PersonRow, SearchBox, TopAppBar},
    utils::use_app_colors,
};

use super::draft::GROUP_DRAFT;
use super::use_user_search::{UserSearch, use_user_search};

#[derive(PartialEq)]
pub struct NewGroup;

impl Component for NewGroup {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();

        let search: State<String> = use_state(String::new);
        let user_search = use_user_search(search);
        let UserSearch {
            searching,
            suggestions,
            ..
        } = user_search;
        // Bumped when the draft's invitees change; read below so it re-renders.
        let mut invitees_tick: State<u32> = use_state(|| 0u32);
        let _ = *invitees_tick.read();

        // Start from an empty invitee list.
        use_hook(|| {
            if let Ok(mut draft) = GROUP_DRAFT.lock() {
                draft.invitees.clear();
            }
        });

        let is_searching = *searching.read();
        let is_empty_search = search.read().trim().is_empty();

        let display_list = user_search.shown(&search.read());

        let invitees = super::draft::invitees();
        let invitee_ids: Vec<String> = invitees.iter().map(|u| u.user_id.clone()).collect();
        let has_invitees = !invitee_ids.is_empty();
        let has_suggestions = !suggestions.read().is_empty();

        rect()
            .expanded()
            .vertical()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new("New Group"))
            // Search input
            .child(
                rect()
                    .width(Size::fill())
                    .padding(Gaps::new(8., 16., 8., 16.))
                    .child(SearchBox {
                        value: search,
                        placeholder: "Search by user ID or name…",
                        auto_focus: true,
                    }),
            )
            // Invited users chips
            .child(slot(has_invitees.then(|| {
                picked_users(
                    &invitees,
                    move |user_id| {
                        if let Ok(mut draft) = GROUP_DRAFT.lock() {
                            draft.invitees.retain(|u| u.user_id != user_id);
                        }
                        *invitees_tick.write() += 1;
                    },
                    c,
                )
                .into_element()
            })))
            // Search results / spinner / suggestions
            .child(if is_searching {
                rect()
                    .width(Size::fill())
                    .height(Size::px(80.))
                    .center()
                    .child(CircularLoader::new().size(28.))
                    .into_element()
            } else {
                let show_label = is_empty_search && has_suggestions && !display_list.is_empty();
                let mut list = rect()
                    .vertical()
                    .width(Size::fill())
                    .height(Size::flex(1.0));
                if show_label {
                    list = list.child(
                        rect()
                            .width(Size::fill())
                            .padding(Gaps::new(4., 16., 4., 16.))
                            .child(
                                label()
                                    .text("Recent contacts")
                                    .font_size(12.)
                                    .color(c.on_surface_muted),
                            ),
                    );
                }
                let mut rows = rect().vertical().width(Size::fill());
                for user in display_list {
                    let added = invitee_ids.contains(&user.user_id);
                    let key = user.user_id.clone();
                    // A tap anywhere on the row adds or removes the person.
                    let toggle = {
                        let user = user.clone();
                        move || {
                            if let Ok(mut draft) = GROUP_DRAFT.lock() {
                                if draft.invitees.iter().any(|u| u.user_id == user.user_id) {
                                    draft.invitees.retain(|u| u.user_id != user.user_id);
                                } else {
                                    draft.invitees.push(user.clone());
                                }
                            }
                            let mut tick = invitees_tick;
                            *tick.write() += 1;
                        }
                    };
                    let trailing = if added {
                        SvgViewer::new(freya_icons::lucide::check())
                            .color(c.primary)
                            .width(Size::px(20.))
                            .height(Size::px(20.))
                            .into_element()
                    } else {
                        let toggle = toggle.clone();
                        IconButton::new(freya_icons::lucide::plus(), c.primary, move |_| toggle())
                            .tooltip("Add")
                            .size(32., 18.)
                            .background(c.surface_container)
                            .into_element()
                    };
                    rows = rows.child(
                        rect().key(key).width(Size::fill()).child(
                            PersonRow::new(&user.user_id, &user.display_name, user.avatar.clone())
                                .trailing(trailing)
                                .on_press(move |_| toggle()),
                        ),
                    );
                }
                list.child(
                    ScrollView::new()
                        .width(Size::fill())
                        .height(Size::flex(1.))
                        .child(rows),
                )
                .content(Content::Flex)
                .into_element()
            })
            // Next button
            .child(
                rect()
                    .width(Size::fill())
                    .padding(Gaps::new(12., 16., 12., 16.))
                    .child(if has_invitees {
                        Button::new()
                            .on_press(|_| {
                                crate::app::navigation::push(Route::NewGroupConfig);
                            })
                            .child(
                                rect()
                                    .horizontal()
                                    .spacing(8.)
                                    .cross_align(Alignment::Center)
                                    .child(label().text("Next"))
                                    .child(
                                        SvgViewer::new(freya_icons::lucide::arrow_right())
                                            .width(Size::px(16.))
                                            .height(Size::px(16.)),
                                    ),
                            )
                            .into_element()
                    } else {
                        rect().into_element()
                    }),
            )
    }
}
