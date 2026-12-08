use freya::prelude::*;

use crate::utils::avatars::AvatarSource;

use crate::ui::components::HoverableExt;
use freya_query::prelude::*;

use crate::ui::pages::home::room_list_item::{RoomListItem, RoomSummary};
use crate::utils::matrix::CLIENT;
use crate::utils::queries::FetchMutualRooms;

use super::{Avatar, adaptive_sheet};
use crate::utils::{on_tokio, use_app_colors, use_watch_tick};

/// Rooms in common scroll past this height.
const COMMON_ROOMS_MAX_H: f32 = 280.;

#[derive(Clone, PartialEq)]
pub struct UserPopupInfo {
    pub user_id: String,
    pub display_name: String,
    pub avatar: Option<AvatarSource>,
}

#[derive(PartialEq)]
pub struct UserPopupOverlay {
    pub open: State<Option<UserPopupInfo>>,
}

impl Component for UserPopupOverlay {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let mut open = self.open;
        let info_opt = self.open.read().clone();

        // Hooks must always be called; use empty key when no user is selected.
        let user_id_key = info_opt
            .as_ref()
            .map(|i| i.user_id.clone())
            .unwrap_or_default();
        let mutual_query = use_query(Query::new(user_id_key.clone(), FetchMutualRooms));
        let mutual_state = mutual_query.read();
        let is_loading = mutual_state.state().is_pending() || mutual_state.state().is_loading();
        let common_room_ids = mutual_state.state().ok().cloned().unwrap_or_default();
        drop(mutual_state);

        // Their cross-signing trust: `None` while unknown or without identity.
        let verified: State<Option<bool>> = use_state(|| None);
        let changed = use_watch_tick(&crate::utils::verification::changed());
        let trust_key = (user_id_key.clone(), *changed.read());
        use_side_effect_with_deps(&trust_key, move |(user_id, _)| {
            let mut verified = verified;
            verified.set(None);
            let Ok(user_id) = matrix_sdk::ruma::UserId::parse(user_id.as_str()) else {
                return;
            };
            spawn(async move {
                let trust = on_tokio(crate::utils::verification::user_verified(user_id))
                    .await
                    .flatten();
                verified.set(trust);
            });
        });

        // Their social profile (MSC4501), from their Matrix profile.
        let profile_room: State<Option<String>> = use_state(|| None);
        use_side_effect_with_deps(&user_id_key, move |user_id| {
            let mut profile_room = profile_room;
            profile_room.set(None);
            let Ok(user_id) = matrix_sdk::ruma::UserId::parse(user_id.as_str()) else {
                return;
            };
            spawn(async move {
                let found = on_tokio(async move {
                    let (room_id, via) =
                        crate::utils::social::profile::profile_room_of(&user_id).await?;
                    crate::utils::social::follow::remember_via(room_id.as_str(), via);
                    Some(room_id.to_string())
                })
                .await
                .flatten();
                profile_room.set(found);
            });
        });

        // Whether we ignore them; `None` while unknown, and for ourselves.
        let ignored: State<Option<bool>> = use_state(|| None);
        let ignore_tick = use_watch_tick(&crate::utils::account::changes());
        let ignore_key = (user_id_key.clone(), *ignore_tick.read());
        use_side_effect_with_deps(&ignore_key, move |(user_id, _)| {
            let mut ignored = ignored;
            ignored.set(None);
            let is_me = crate::utils::matrix::my_user_id().as_deref() == Some(user_id.as_str());
            if user_id.is_empty() || is_me {
                return;
            }
            let user_id = user_id.clone();
            spawn(async move {
                if let Some(value) = on_tokio(crate::utils::account::is_ignored(user_id)).await {
                    ignored.set(Some(value));
                }
            });
        });

        let Some(info) = info_opt else {
            return rect().into_element();
        };
        let common_rooms: Vec<_> = common_room_ids
            .iter()
            .filter_map(|id| crate::utils::matrix::get_room(id))
            .collect();
        let has_dm = CLIENT
            .get()
            .and_then(|client| {
                matrix_sdk::ruma::UserId::parse(&info.user_id)
                    .ok()
                    .and_then(|uid| client.get_dm_room(&uid))
            })
            .is_some();
        let common_count = common_rooms.len();
        let user = crate::utils::users::UserInfo {
            user_id: info.user_id.clone(),
            display_name: info.display_name.clone(),
            avatar: info.avatar.clone(),
        };

        let header = rect()
            .horizontal()
            .width(Size::fill())
            .content(Content::Flex)
            .spacing(16.)
            .cross_align(Alignment::Center)
            .child(Avatar {
                size: 56.,
                source: info.avatar.clone(),
                name: info.display_name.clone(),
                color: crate::utils::id_color(&info.user_id),
            })
            .child(
                rect()
                    .vertical()
                    .width(Size::flex(1.))
                    .spacing(2.)
                    .child(name_row(
                        &info.display_name,
                        *verified.read() == Some(true),
                        c,
                    ))
                    .child(
                        label()
                            .width(Size::fill())
                            .text(info.user_id.clone())
                            .max_lines(1)
                            .text_overflow(TextOverflow::Ellipsis)
                            .font_size(13.)
                            .color(c.on_surface_variant),
                    ),
            );
        let dm_button = rect()
            .width(Size::fill())
            .padding(Gaps::new(14., 0., 14., 0.))
            .corner_radius(24.)
            .background(c.primary)
            .overflow(Overflow::Clip)
            .center()
            .on_press(move |_| {
                open.set(None);
                crate::app::navigation::open_dm(user.clone());
            })
            .child(
                label()
                    .text(if has_dm { "Open DM" } else { "Send message" })
                    .font_size(16.)
                    .font_weight(FontWeight::MEDIUM)
                    .color(c.on_primary),
            )
            .hoverable(Size::fill(), Size::auto(), 24.);
        let common = (!is_loading && common_count > 0).then(|| {
            rect()
                .vertical()
                .width(Size::fill())
                .spacing(2.)
                .child(
                    rect().padding(Gaps::new(0., 16., 0., 16.)).child(
                        label()
                            .text(format!(
                                "{common_count} room{} in common",
                                if common_count == 1 { "" } else { "s" }
                            ))
                            .font_size(12.)
                            .font_weight(FontWeight::MEDIUM)
                            .color(c.primary),
                    ),
                )
                .child(
                    ScrollView::new()
                        .width(Size::fill())
                        .height(Size::auto())
                        .max_height(Size::px(COMMON_ROOMS_MAX_H))
                        .children(common_rooms.into_iter().map(|room| {
                            RoomListItem {
                                summary: RoomSummary::new(room),
                            }
                            .into_element()
                        })),
                )
        });
        let body = rect()
            .vertical()
            .width(Size::fill())
            .spacing(16.)
            .child(
                rect()
                    .vertical()
                    .width(Size::fill())
                    .padding(Gaps::new(0., 16., 0., 16.))
                    .spacing(16.)
                    .child(header)
                    .child(dm_button)
                    .maybe_child(profile_room.read().clone().map(|room_id| {
                        crate::ui::components::dialog_button(
                            "View profile",
                            None,
                            c.primary,
                            EventHandler::new(move |_| {
                                open.set(None);
                                crate::app::navigation::push(crate::Route::ProfilePage {
                                    room_id: room_id.clone(),
                                });
                            }),
                        )
                    }))
                    .maybe_child((*ignored.read()).map(|is_ignored| {
                        let user_id = info.user_id.clone();
                        crate::ui::components::dialog_button(
                            if is_ignored { "Unignore" } else { "Ignore" },
                            None,
                            if is_ignored { c.primary } else { c.error },
                            EventHandler::new(move |_| {
                                let user_id = user_id.clone();
                                tokio::spawn(async move {
                                    if let Err(e) =
                                        crate::utils::account::set_ignored(user_id, !is_ignored)
                                            .await
                                    {
                                        tracing::warn!("ignore user: {}", e.message());
                                    }
                                });
                            }),
                        )
                    }))
                    .maybe_child((*verified.read() == Some(false)).then(|| {
                        let user_id = info.user_id.clone();
                        verify_button(c, move || {
                            open.set(None);
                            crate::utils::verification::verify_user(user_id.clone());
                        })
                    })),
            )
            .maybe_child(common);

        // Android: a bottom sheet, the mobile way; a popup elsewhere.
        let body = if cfg!(target_os = "android") {
            rect().padding(Gaps::new(0., 8., 8., 8.)).child(body).into()
        } else {
            body.into()
        };
        adaptive_sheet(c, None, move || open.set(None), [body])
    }
}

/// The name, with a shield once we verified them.
fn name_row(name: &str, verified: bool, c: crate::utils::const_values::AppColors) -> Element {
    rect()
        .horizontal()
        .width(Size::fill())
        .content(Content::Flex)
        .cross_align(Alignment::Center)
        .spacing(6.)
        .child(
            label()
                .width(Size::flex(1.))
                .text(name.to_string())
                .max_lines(1)
                .text_overflow(TextOverflow::Ellipsis)
                .font_size(18.)
                .font_weight(FontWeight::MEDIUM)
                .color(c.on_surface),
        )
        .maybe_child(verified.then(|| {
            SvgViewer::new(freya_icons::lucide::shield_check())
                .color(c.primary)
                .width(Size::px(18.))
                .height(Size::px(18.))
                .into_element()
        }))
        .into_element()
}

/// Starts verifying them (they have an identity we haven't verified).
fn verify_button(
    c: crate::utils::const_values::AppColors,
    mut on_press: impl FnMut() + 'static,
) -> Element {
    rect()
        .horizontal()
        .width(Size::fill())
        .padding(Gaps::new(12., 0., 12., 0.))
        .corner_radius(24.)
        .border(
            Border::new()
                .fill(c.outline_variant)
                .width(1.)
                .alignment(BorderAlignment::Inner),
        )
        .center()
        .spacing(8.)
        .on_press(move |_| on_press())
        .child(
            SvgViewer::new(freya_icons::lucide::shield())
                .color(c.primary)
                .width(Size::px(18.))
                .height(Size::px(18.)),
        )
        .child(
            label()
                .text("Verify")
                .font_size(15.)
                .font_weight(FontWeight::MEDIUM)
                .color(c.primary),
        )
        .hoverable(Size::fill(), Size::auto(), 24.)
}
