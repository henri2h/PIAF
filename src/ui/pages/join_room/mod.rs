//! Joining a room or space: an address or link typed or pasted (`#room:server`,
//! `!id:server`, matrix.to, `matrix:`), else a server's public directory
//! (all of it before typing): mine, or another picked over federation.

use std::time::Duration;

use freya::prelude::*;

use crate::Route;
use crate::ui::components::{Avatar, ListItem, SearchBox, TopAppBar, empty_state, loading_state};
use crate::utils::avatars::AvatarSource;
use crate::utils::const_values::AppColors;
use crate::utils::debounced_search::{Ticket, use_debounced_search};
use crate::utils::directory::{self, Joined, Listed};
use crate::utils::{id_color, on_tokio, use_app_colors};

mod create_space;
mod server_picker;
mod server_sheet;
pub use create_space::CreateSpacePage;
use server_picker::ServerPicker;
use server_sheet::ServerSheet;

const DEBOUNCE: Duration = Duration::from_millis(350);

#[derive(PartialEq)]
pub struct JoinRoomPage;

impl Component for JoinRoomPage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let query = use_state(String::new);
        // The directory listed: `None` for my server's.
        let server = use_state(|| None::<String>);
        let typing = use_state(|| false);
        let mut results = use_state(|| None::<Result<Vec<Listed>, String>>);
        // The row being joined, and what happened to the last one.
        let joining = use_state(|| None::<String>);
        let notice = use_state(|| None::<Result<String, String>>);
        let deps = (query.read().clone(), server.read().clone());
        use_debounced_search(
            &deps,
            DEBOUNCE,
            move |_: &(String, Option<String>)| true,
            move |(text, server): (String, Option<String>), ticket: Ticket| async move {
                results.set(None);
                let found = on_tokio(async move {
                    match directory::parse_address(&text) {
                        Some((target, mut via)) => {
                            // An address without its own server: try the picked one too.
                            if let Some(s) = server
                                .as_deref()
                                .and_then(|s| matrix_sdk::ruma::OwnedServerName::try_from(s).ok())
                                && !via.contains(&s)
                            {
                                via.push(s);
                            }
                            directory::preview(target, via).await.map(|r| vec![r])
                        }
                        None => directory::search(&text, server).await,
                    }
                })
                .await;
                if ticket.is_current() {
                    results.set(found);
                }
            },
        );

        let busy = joining.read().clone();
        let body = match results.read().clone() {
            None => loading_state(None, c).into_element(),
            Some(Err(message)) => empty_state(
                freya_icons::lucide::circle_alert(),
                &message,
                Some(if server.read().is_some() && directory::parse_address(&query.read()).is_none() {
                    "It may not exist, be offline, or not share its directory with other servers"
                } else {
                    "Check the address: #name:server, or a matrix.to link"
                }),
                c,
            )
            .into_element(),
            Some(Ok(found)) if found.is_empty() => empty_state(
                freya_icons::lucide::search(),
                "Nothing found",
                Some("Only public rooms are listed. Paste an address or link to join another one"),
                c,
            )
            .into_element(),
            Some(Ok(found)) => ScrollView::new()
                .width(Size::fill())
                .height(Size::fill())
                .child(
                    rect().vertical().width(Size::fill()).children(
                        found
                            .into_iter()
                            .map(|room| listed_row(room, busy.as_deref(), joining, notice, c)),
                    ),
                )
                .into_element(),
        };

        let notice_line = notice.read().clone().map(|n| {
            let (text, color) = match n {
                Ok(text) => (text, c.on_surface_variant),
                Err(text) => (text, c.error),
            };
            rect()
                .width(Size::fill())
                .padding(Gaps::new(0., 16., 8., 16.))
                .child(
                    label()
                        .width(Size::fill())
                        .text(text)
                        .font_size(14.)
                        .color(color),
                )
        });

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new("Join a room"))
            .child(
                rect()
                    .width(Size::fill())
                    .padding(Gaps::new(4., 16., 8., 16.))
                    .child(SearchBox {
                        value: query,
                        placeholder: "Name, #address:server or link",
                        auto_focus: false,
                    }),
            )
            .child(ServerPicker { server, typing })
            .maybe_child(notice_line)
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(body),
            )
            .maybe_child(
                typing
                    .read()
                    .then(|| ServerSheet { server, typing }.into_element()),
            )
    }
}

/// A room or space that can be joined: tapping it joins (or asks to), then
/// opens it; one already joined just opens.
pub fn listed_row(
    room: Listed,
    busy: Option<&str>,
    mut joining: State<Option<String>>,
    mut notice: State<Option<Result<String, String>>>,
    c: AppColors,
) -> Element {
    let joined = directory::is_joined(&room.room_id);
    let this_busy = busy == Some(room.room_id.as_str());
    let any_busy = busy.is_some();
    let action = if joined {
        "Open"
    } else if room.knock {
        "Ask to join"
    } else {
        "Join"
    };
    let mut supporting = room.subtitle();
    if room.is_space {
        supporting = format!("Space · {supporting}");
    }
    if let Some(topic) = room.topic.as_deref().filter(|t| !t.trim().is_empty()) {
        supporting = format!("{supporting} · {}", topic.lines().next().unwrap_or(""));
    }
    let key = room.room_id.clone();
    let trailing: Element = if this_busy {
        CircularLoader::new().size(22.).into_element()
    } else {
        pill(action, joined, c).into_element()
    };
    rect()
        .key(&key)
        .width(Size::fill())
        .child(
            ListItem::new(room.name.clone())
                .leading(Avatar {
                    size: 40.,
                    source: room
                        .avatar
                        .as_ref()
                        .map(|u| AvatarSource::Mxc(u.to_string())),
                    name: room.name.clone(),
                    color: id_color(&room.room_id),
                })
                .supporting(supporting)
                .trailing(trailing)
                .on_press(move |_| {
                    if any_busy {
                        return;
                    }
                    if directory::is_joined(&room.room_id) {
                        open(&room.room_id);
                        return;
                    }
                    joining.set(Some(room.room_id.clone()));
                    notice.set(None);
                    let target = room.clone();
                    spawn(async move {
                        let result = on_tokio(directory::join(target)).await;
                        joining.set(None);
                        match result {
                            Some(Ok(Joined::Room(id))) => open(&id),
                            Some(Ok(Joined::Requested)) => notice.set(Some(Ok(
                                "Request sent: you'll join once a member lets you in".into(),
                            ))),
                            Some(Err(e)) => notice.set(Some(Err(e))),
                            None => notice.set(Some(Err("Couldn't join".into()))),
                        }
                    });
                }),
        )
        .into_element()
}

/// Opens a joined room, or a space's rooms (Android: its page; desktop: the
/// rail selects it).
pub fn open(room_id: &str) {
    if directory::joined_space(room_id) {
        if cfg!(target_os = "android") {
            crate::app::navigation::push(Route::SpacePage {
                space_id: room_id.to_string(),
            });
        } else {
            crate::utils::spaces::select(crate::utils::spaces::Selection {
                space: Some(room_id.to_string()),
                sub: None,
            });
            freya_router::prelude::RouterContext::get().replace(Route::HomePage);
        }
    } else {
        crate::app::navigation::navigate_to_room(room_id.to_string());
    }
}

fn pill(text: &str, outlined: bool, c: AppColors) -> Rect {
    let (bg, fg) = if outlined {
        (c.surface, c.primary)
    } else {
        (c.primary, c.on_primary)
    };
    rect()
        .height(Size::px(32.))
        .padding(Gaps::new(0., 14., 0., 14.))
        .corner_radius(16.)
        .border(
            Border::new()
                .fill(c.outline_variant)
                .width(if outlined { 1. } else { 0. }),
        )
        .background(bg)
        .center()
        .child(
            label()
                .text(text.to_string())
                .font_size(14.)
                .font_weight(FontWeight::MEDIUM)
                .color(fg),
        )
}
