//! The feed (MSC4501): posts of the profiles and groups the user follows,
//! newest first. Built by `utils::social::feed`; comments open the post's
//! thread.

mod discover;
mod invite_row;
mod post_card;

pub use discover::DiscoverPage;

use freya::prelude::*;

use crate::Route;
use crate::app::navigation::push;
use crate::ui::components::{
    MediaViewer, MediaViewerItem, TopAppBar, dialog_button, empty_state, loading_state, slot,
    viewer_overlay,
};
use crate::utils::social::feed;
use crate::utils::timeline_media;
use crate::utils::{use_app_colors, use_watch};
use invite_row::InviteRow;
pub(crate) use post_card::PostCard;

/// Older posts load once the end is this close.
pub(crate) const LOAD_AHEAD: f32 = 800.;
/// Above the feed and its app bar.
const VIEWER_LAYER: i16 = 1000;

#[derive(PartialEq)]
pub struct FeedPage;

impl Component for FeedPage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        use_hook(feed::start);
        let snapshot = use_watch(feed::receiver());
        // My profile, or creating it when there is none.
        let open_my_profile = move || {
            let mine = crate::utils::on_tokio(async {
                crate::utils::social::profile::my_profile_room()
                    .await
                    .map(|room| room.room_id().to_string())
            });
            spawn(async move {
                match mine.await.flatten() {
                    Some(room_id) => push(Route::ProfilePage { room_id }),
                    None => push(Route::CreateProfilePage),
                }
            });
        };
        let image_viewer = use_state(|| None::<String>);
        let scroll = crate::utils::use_remembered_scroll("feed").scroll;
        let mut viewport = use_state(|| 0f32);
        let mut content_h = use_state(|| 0f32);
        // Near the end: older posts.
        crate::utils::use_load_near_end(
            scroll,
            move || *viewport.read(),
            move || *content_h.read(),
            LOAD_AHEAD,
            || {
                let feed = feed::receiver().borrow();
                feed.ready && feed.has_more && !feed.loading
            },
            feed::load_more,
        );

        let feed = snapshot.read().clone();
        let invites = (!feed.invites.is_empty()).then(|| {
            rect()
                .vertical()
                .width(Size::fill())
                .children(feed.invites.iter().map(|room_id| {
                    rect()
                        .key(room_id)
                        .width(Size::fill())
                        .child(InviteRow {
                            room_id: room_id.clone(),
                        })
                        .into_element()
                }))
                .into_element()
        });
        let body = if !feed.ready {
            loading_state(None, c).into_element()
        } else if feed.rooms == 0 {
            let create = open_my_profile;
            empty_state(
                freya_icons::lucide::rss(),
                "Your feed is empty",
                Some("Create your profile, then follow people and groups to see their posts here"),
                c,
            )
            .child(dialog_button(
                "Create your profile",
                Some(c.primary),
                c.on_primary,
                EventHandler::new(move |_| create()),
            ))
            .into_element()
        } else if feed.posts.is_empty() && !feed.has_more {
            empty_state(
                freya_icons::lucide::rss(),
                "No posts yet",
                Some("Posts from the profiles and groups you follow show here"),
                c,
            )
            .into_element()
        } else {
            let cards = feed.posts.iter().map(|post| {
                let key = post
                    .item
                    .as_event()
                    .map(|e| match e.event_id() {
                        Some(id) => id.to_string(),
                        None => format!("{:?}", e.identifier()),
                    })
                    .unwrap_or_default();
                rect()
                    .key(&key)
                    .width(Size::fill())
                    .child(PostCard {
                        post: post.clone(),
                        image_viewer,
                        links_profile: true,
                    })
                    .into_element()
            });
            let footer = (feed.has_more || feed.loading).then(|| {
                rect()
                    .width(Size::fill())
                    .height(Size::px(72.))
                    .center()
                    .child(CircularLoader::new().size(24.))
            });
            ScrollView::new_controlled(scroll)
                .width(Size::fill())
                .height(Size::fill())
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
                        .children(cards)
                        .maybe_child(footer)
                        // The last card scrolls clear of the new post button.
                        .child(rect().height(Size::px(crate::ui::components::FAB_CLEARANCE))),
                )
                .into_element()
        };

        let viewer = image_viewer_overlay(&feed.posts, image_viewer);
        let mut app_bar = TopAppBar::new("Feed");
        // A tab on Android; desktop opens it from the home bar, so it goes back.
        if cfg!(target_os = "android") {
            app_bar.on_back = None;
        }

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(
                app_bar
                    .action(freya_icons::lucide::search(), || push(Route::DiscoverPage))
                    .action(freya_icons::lucide::circle_user(), move || {
                        let open = open_my_profile;
                        open()
                    }),
            )
            .child(slot(invites))
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(body),
            )
            // Posting happens on my profile (its composer): opened from here.
            .maybe_child(feed.ready.then(|| {
                crate::ui::components::fab(
                    freya_icons::lucide::pencil(),
                    "New post",
                    c,
                    1.,
                    false,
                    open_my_profile,
                )
            }))
            .maybe_child(viewer)
    }
}

/// The image viewer over a list of posts, while one of their pictures is open.
pub(crate) fn image_viewer_overlay(
    posts: &[feed::FeedPost],
    image_viewer: State<Option<String>>,
) -> Option<Element> {
    image_viewer.read().is_some().then(|| {
        let items = MediaViewerItem::from_entries(
            posts
                .iter()
                .flat_map(|post| timeline_media::entries(&post.item)),
        );
        viewer_overlay(
            MediaViewer {
                items,
                selected_key: image_viewer,
                on_load_more: None,
                on_show_in_chat: None,
            },
            VIEWER_LAYER,
        )
    })
}
