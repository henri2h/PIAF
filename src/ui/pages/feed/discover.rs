//! Finding profiles and groups to follow: my server's public directory,
//! narrowed to social rooms (all of them before typing).

use std::time::Duration;

use freya::prelude::*;

use crate::Route;
use crate::app::navigation::push;
use crate::ui::components::{Avatar, ListItem, SearchBox, TopAppBar, empty_state, loading_state};
use crate::utils::avatars::AvatarSource;
use crate::utils::debounced_search::{Ticket, use_debounced_search};
use crate::utils::social::SocialKind;
use crate::utils::social::follow::{self, Found};
use crate::utils::{id_color, on_tokio, use_app_colors};

const DEBOUNCE: Duration = Duration::from_millis(350);

#[derive(PartialEq)]
pub struct DiscoverPage;

impl Component for DiscoverPage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let query = use_state(String::new);
        let mut results = use_state(|| None::<Result<Vec<Found>, String>>);
        let text = query.read().clone();
        use_debounced_search(
            &text,
            DEBOUNCE,
            move |_: &String| true,
            move |text: String, ticket: Ticket| async move {
                let found = on_tokio(async move { follow::discover(&text).await }).await;
                if ticket.is_current() {
                    results.set(found);
                }
            },
        );

        let body = match results.read().clone() {
            None => loading_state(None, c).into_element(),
            Some(Err(message)) => {
                empty_state(freya_icons::lucide::circle_alert(), &message, None, c).into_element()
            }
            Some(Ok(found)) if found.is_empty() => empty_state(
                freya_icons::lucide::search(),
                "Nothing found",
                Some("Only public profiles and groups are listed"),
                c,
            )
            .into_element(),
            Some(Ok(found)) => ScrollView::new()
                .width(Size::fill())
                .height(Size::fill())
                .child(
                    rect()
                        .vertical()
                        .width(Size::fill())
                        .children(found.into_iter().map(row)),
                )
                .into_element(),
        };

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new("Discover"))
            .child(
                rect()
                    .width(Size::fill())
                    .padding(Gaps::new(4., 16., 8., 16.))
                    .child(SearchBox {
                        value: query,
                        placeholder: "Search profiles and groups",
                        auto_focus: false,
                    }),
            )
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(body),
            )
    }
}

fn row(found: Found) -> Element {
    let followed = crate::utils::matrix::get_room(&found.room_id)
        .is_some_and(|r| r.state() == matrix_sdk::RoomState::Joined);
    let privacy = if found.knock { "Private" } else { "Public" };
    let kind = match found.kind {
        SocialKind::Profile => "profile",
        SocialKind::Group => "group",
    };
    let count = format!(
        "{privacy} {kind} · {}",
        found.kind.count_label(found.members)
    );
    let supporting = match (&found.topic, followed) {
        (_, true) => format!("{count} · Following"),
        (Some(topic), false) => format!("{count} · {topic}"),
        (None, false) => count,
    };
    let room_id = found.room_id.clone();
    rect()
        .key(&found.room_id)
        .width(Size::fill())
        .child(
            ListItem::new(found.name.clone())
                .leading(Avatar {
                    size: 40.,
                    source: found
                        .avatar
                        .as_ref()
                        .map(|u| AvatarSource::Mxc(u.to_string())),
                    name: found.name.clone(),
                    color: id_color(&found.room_id),
                })
                .supporting(supporting)
                .chevron()
                .on_press(move |_| {
                    push(Route::ProfilePage {
                        room_id: room_id.clone(),
                    })
                }),
        )
        .into_element()
}
