use freya::prelude::*;
use matrix_sdk::ruma::{OwnedMxcUri, OwnedUserId};

use super::follow_requests::follow_requests;
use super::header::header;
use crate::ui::components::{TopAppBar, confirm_dialog, slot};
use crate::ui::pages::feed::{LOAD_AHEAD, PostCard, image_viewer_overlay};
use crate::ui::pages::room::use_room_feed_view;
use crate::utils::social::SocialKind;
use crate::utils::social::feed::FeedPost;
use crate::utils::social::post::is_post;
use crate::utils::social::{follow, profile};
use crate::utils::{on_tokio, use_app_colors, use_load_near_end};

#[derive(PartialEq)]
pub(super) struct ProfileView {
    pub room_id: String,
}

/// Loaded off the UI thread.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Info {
    pub owner: Option<OwnedUserId>,
    pub mine: bool,
    pub requests: Vec<(OwnedUserId, String)>,
    /// Its cover picture (MSC4221 banner).
    pub banner: Option<OwnedMxcUri>,
}

impl Component for ProfileView {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let room_id = self.room_id.clone();
        let view = use_room_feed_view(&room_id);
        let image_viewer = use_state(|| None::<String>);
        let mut info = use_state(Info::default);
        let refresh = use_state(|| 0u32);
        let mut confirm_unfollow = use_state(|| false);
        let scroll = use_scroll_controller(ScrollConfig::default);
        let mut viewport = use_state(|| 0f32);
        let mut content_h = use_state(|| 0f32);

        // Owner, and the follow requests (again after answering one).
        {
            let room_id = room_id.clone();
            use_side_effect(move || {
                let _ = refresh.read();
                let room_id = room_id.clone();
                let loaded = on_tokio(async move {
                    let room = crate::utils::matrix::get_room(&room_id)?;
                    let owner = profile::owner_of(&room).await;
                    let me = crate::utils::matrix::my_user_id();
                    let mine = owner.as_ref().is_some_and(|o| Some(o.to_string()) == me);
                    let requests = if mine {
                        follow::follow_requests(&room_id).await
                    } else {
                        vec![]
                    };
                    let banner = profile::banner_of(&room).await;
                    Some(Info {
                        owner,
                        mine,
                        requests,
                        banner,
                    })
                });
                spawn(async move {
                    if let Some(Some(loaded)) = loaded.await {
                        info.set(loaded);
                    }
                });
            });
        }
        // Near the end: older posts.
        {
            let view = view.clone();
            use_load_near_end(
                scroll,
                move || *viewport.read(),
                move || *content_h.read(),
                LOAD_AHEAD,
                || true,
                move || view.load_older(),
            );
        }

        let room = crate::utils::matrix::get_room(&room_id);
        let kind = room
            .as_ref()
            .and_then(SocialKind::of)
            .unwrap_or(SocialKind::Profile);
        let name = room
            .as_ref()
            .and_then(|r| r.cached_display_name().map(|n| n.to_string()))
            .unwrap_or_default();
        let info_now = info.read().clone();

        let posts: Vec<FeedPost> = view
            .items()
            .read()
            .iter()
            .rev()
            .filter_map(|item| {
                let event = item.as_event()?;
                is_post(event).then_some(())?;
                Some(FeedPost {
                    room_id: room_id.clone(),
                    kind,
                    item: item.clone(),
                    ts: event.timestamp().0.into(),
                })
            })
            .collect();
        let empty = posts.is_empty() && view.at_start() && !view.loading();
        let cards = posts.iter().map(|post| {
            let key = post
                .item
                .as_event()
                .map(|e| format!("{:?}", e.identifier()))
                .unwrap_or_default();
            rect()
                .key(&key)
                .width(Size::fill())
                .child(PostCard {
                    post: post.clone(),
                    image_viewer,
                    links_profile: false,
                })
                .into_element()
        });

        let list = ScrollView::new_controlled(scroll)
            .width(Size::fill())
            .height(Size::flex(1.))
            .on_sized(move |e: Event<SizedEventData>| {
                viewport.set_if_modified(e.area.height());
            })
            .child(
                rect()
                    .vertical()
                    .width(Size::fill())
                    .on_sized(move |e: Event<SizedEventData>| {
                        content_h.set_if_modified(e.area.height());
                    })
                    .child(header(
                        &room_id,
                        &name,
                        kind,
                        &info_now,
                        confirm_unfollow,
                        c,
                    ))
                    .maybe_child(
                        (!info_now.requests.is_empty())
                            .then(|| follow_requests(&room_id, &info_now.requests, refresh, c)),
                    )
                    .children(cards)
                    .maybe_child(empty.then(|| {
                        rect()
                            .width(Size::fill())
                            .padding(Gaps::new(32., 16., 32., 16.))
                            .center()
                            .child(
                                label()
                                    .text("No posts yet")
                                    .font_size(14.)
                                    .color(c.on_surface_muted),
                            )
                    }))
                    .maybe_child(view.loading().then(|| {
                        rect()
                            .width(Size::fill())
                            .height(Size::px(64.))
                            .center()
                            .child(CircularLoader::new().size(24.))
                    })),
            );

        // Mine, or a group: the composer posts here.
        let can_post = info_now.mine || kind == SocialKind::Group;
        let unfollow = (*confirm_unfollow.read()).then(|| {
            let room_id = room_id.clone();
            // The page's: a task of the dialog would end as it closes.
            let scope = current_scope_id();
            confirm_dialog(
                "Unfollow?",
                "Their posts will no longer show in your feed.",
                "Unfollow",
                move || confirm_unfollow.set(false),
                move || {
                    confirm_unfollow.set(false);
                    let room_id = room_id.clone();
                    let left = on_tokio(async move { follow::unfollow(&room_id).await });
                    spawn_in_scope(
                        async move {
                            if let Some(Ok(())) = left.await {
                                crate::app::navigation::go_back_or_home();
                            }
                        },
                        scope,
                    );
                },
            )
            .into_element()
        });

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new(name.clone()))
            .child(list)
            .child(slot(can_post.then(|| view.composer(&room_id))))
            .maybe_child(image_viewer_overlay(&posts, image_viewer))
            .maybe_child(unfollow)
    }
}
