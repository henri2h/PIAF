//! One post in the feed: who posted it (and where, for a group), what it
//! says (or its poll), what it reposts, and its likes, comments and reposts.

use freya::prelude::*;
use matrix_sdk_ui::timeline::{
    EventTimelineItem, MsgLikeContent, MsgLikeKind, TimelineItemContent,
};

use crate::Route;
use crate::app::navigation::push;
use crate::ui::components::{Avatar, HoverableExt};
use crate::ui::pages::room::{post_content, post_poll};
use crate::utils::avatars::AvatarSource;
use crate::utils::const_values::AppColors;
use crate::utils::haptics::{self, Haptic};
use crate::utils::social::feed::{self, FeedPost};
use crate::utils::social::post::{PostContent, Repost};
use crate::utils::social::{SocialKind, ids, repost};
use crate::utils::{format_timestamp, id_color, use_app_colors};

const AVATAR: f32 = 40.;
/// Pictures fill a phone-width card (bubbles keep theirs at 240).
pub(super) const MEDIA_W: f32 = 360.;

/// The cards' inner width last measured (f32 bits, 0 before any): pictures
/// fill it, and cards mounted later start at it (no jump).
static CARD_W: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn known_card_w() -> f32 {
    match CARD_W.load(std::sync::atomic::Ordering::Relaxed) {
        0 => MEDIA_W,
        bits => f32::from_bits(bits),
    }
}

#[derive(PartialEq)]
pub(crate) struct PostCard {
    pub post: FeedPost,
    /// The feed's image viewer: a tapped picture opens it.
    pub image_viewer: State<Option<String>>,
    /// A tap on the author opens the profile or group it was posted in
    /// (not on that page itself).
    pub links_profile: bool,
}

impl Component for PostCard {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        // Repost: running, then what went wrong (the 🔁 echo shows success).
        let reposting = use_state(|| false);
        let mut media_w = use_state(known_card_w);
        let repost_error = use_state(|| None::<String>);
        let Some(event) = self.post.item.as_event() else {
            return rect().into_element();
        };
        let TimelineItemContent::MsgLike(msg_like) = event.content() else {
            return rect().into_element();
        };
        let room_id = self.post.room_id.clone();
        let event_id = event.event_id().map(|id| id.to_string());
        let item_key = event_id
            .clone()
            .or_else(|| event.transaction_id().map(|id| id.to_string()))
            .unwrap_or_default();
        let sender = crate::utils::room_preview::sender_name(event);

        let body = match (PostContent::from_item(event), &msg_like.kind) {
            (Some(content), _) => post_body(
                &content,
                &room_id,
                &item_key,
                &sender,
                self.image_viewer,
                *media_w.read(),
                c,
            ),
            (None, MsgLikeKind::Poll(poll)) => {
                let room_id = room_id.clone();
                post_poll(
                    poll,
                    event_id.clone(),
                    move |poll_id, answers| feed::vote(&room_id, &poll_id, answers),
                    c,
                )
            }
            _ => return rect().into_element(),
        };
        let open = event_id.clone().map(|event_id| {
            let room_id = room_id.clone();
            move || {
                push(Route::ThreadPage {
                    room_id: room_id.clone(),
                    thread_root: event_id.clone(),
                })
            }
        });

        let mut card = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(14., 16., 6., 16.))
            .spacing(10.)
            .child(header(event, &self.post, &sender, self.links_profile, c))
            .child(
                rect()
                    .width(Size::fill())
                    .on_sized(move |e: Event<SizedEventData>| {
                        let w = e.area.width().floor();
                        if w > 0. && (w - *media_w.peek()).abs() >= 1. {
                            CARD_W.store(w.to_bits(), std::sync::atomic::Ordering::Relaxed);
                            media_w.set(w);
                        }
                    })
                    .child(body),
            )
            .child(footer(
                msg_like,
                &room_id,
                event_id.as_deref(),
                open.clone(),
                (reposting, repost_error),
                c,
            ))
            .maybe_child(repost_error.read().clone().map(|e| {
                label()
                    .width(Size::fill())
                    .text(e)
                    .font_size(13.)
                    .color(c.error)
            }));
        if let Some(open) = open {
            card = card.on_press(move |_| open());
        }
        rect()
            .vertical()
            .width(Size::fill())
            .child(card.hoverable(Size::fill(), Size::auto(), 0.))
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::px(1.))
                    .background(c.outline_variant_light),
            )
            .into_element()
    }
}

/// Avatar, name, and "in Group · time".
fn header(
    event: &EventTimelineItem,
    post: &FeedPost,
    sender: &str,
    links_profile: bool,
    c: AppColors,
) -> Element {
    let user_id = event.sender().to_string();
    let time = format_timestamp(event.timestamp());
    let place = match post.kind {
        SocialKind::Group => crate::utils::matrix::get_room(&post.room_id)
            .and_then(|room| room.cached_display_name().map(|n| n.to_string()))
            .map(|name| format!("in {name} · {time}")),
        SocialKind::Profile => None,
    }
    .unwrap_or(time);
    let row = rect()
        .horizontal()
        .width(Size::fill())
        .content(Content::Flex)
        .cross_align(Alignment::Center)
        .spacing(10.)
        .child(Avatar {
            size: AVATAR,
            source: Some(AvatarSource::member(post.room_id.clone(), user_id.clone())),
            name: sender.to_string(),
            color: id_color(&user_id),
        })
        .child(
            rect()
                .vertical()
                .width(Size::flex(1.))
                .spacing(1.)
                .child(
                    label()
                        .width(Size::fill())
                        .text(sender.to_string())
                        .max_lines(1)
                        .text_overflow(TextOverflow::Ellipsis)
                        .font_size(15.)
                        .font_weight(FontWeight::SEMI_BOLD)
                        .color(c.on_surface),
                )
                .child(
                    label()
                        .width(Size::fill())
                        .text(place)
                        .max_lines(1)
                        .text_overflow(TextOverflow::Ellipsis)
                        .font_size(12.)
                        .color(c.on_surface_muted),
                ),
        );
    if !links_profile {
        return row.into_element();
    }
    let room_id = post.room_id.clone();
    row.on_press(move |e: Event<PressEventData>| {
        // Not the card's own press (which opens the post).
        e.stop_propagation();
        push(Route::ProfilePage {
            room_id: room_id.clone(),
        });
    })
    .into_element()
}

/// The post's own content, then the post it reposts.
fn post_body(
    content: &PostContent,
    room_id: &str,
    item_key: &str,
    sender: &str,
    image_viewer: State<Option<String>>,
    media_w: f32,
    c: AppColors,
) -> Element {
    let own = |msgtype| {
        post_content(
            msgtype,
            room_id,
            item_key.to_string(),
            sender,
            image_viewer,
            media_w,
            c,
        )
    };
    let Some(repost) = &content.repost else {
        return own(&content.msgtype).unwrap_or_else(|| rect().into_element());
    };
    // An inline repost's own content is the original's.
    let (commentary, original) = if repost.inline {
        (None, Some(&content.msgtype))
    } else {
        let has_text = !content.msgtype.body().trim().is_empty();
        (
            has_text.then_some(&content.msgtype),
            repost.content.as_ref(),
        )
    };
    rect()
        .vertical()
        .width(Size::fill())
        .spacing(8.)
        .maybe_child(commentary.and_then(own))
        .child(reposted(
            repost,
            original,
            room_id,
            item_key,
            image_viewer,
            media_w,
            c,
        ))
        .into_element()
}

/// The reposted post, framed and attributed.
fn reposted(
    repost: &Repost,
    original: Option<&matrix_sdk::ruma::events::room::message::MessageType>,
    room_id: &str,
    item_key: &str,
    image_viewer: State<Option<String>>,
    media_w: f32,
    c: AppColors,
) -> Element {
    let author = repost
        .displayname
        .clone()
        .unwrap_or_else(|| repost.sender.clone());
    let content = original.and_then(|msgtype| {
        post_content(
            msgtype,
            room_id,
            format!("{item_key}-repost"),
            &author,
            image_viewer,
            media_w - 26.,
            c,
        )
    });
    rect()
        .vertical()
        .width(Size::fill())
        .spacing(6.)
        .padding(Gaps::new(10., 12., 10., 12.))
        .corner_radius(12.)
        .border(Border::new().fill(c.outline_variant).width(1.))
        .child(
            label()
                .text(format!("{} {author}", ids::REPOST_REACTION))
                .font_size(12.)
                .font_weight(FontWeight::MEDIUM)
                .color(c.on_surface_variant),
        )
        .child(content.unwrap_or_else(|| {
            label()
                .text("The original post isn't available")
                .font_size(13.)
                .color(c.on_surface_muted)
                .into_element()
        }))
        .into_element()
}

/// Like (👍), comments and reposts.
fn footer(
    msg_like: &MsgLikeContent,
    room_id: &str,
    event_id: Option<&str>,
    open: Option<impl FnMut() + Clone + 'static>,
    (mut reposting, mut repost_error): (State<bool>, State<Option<String>>),
    c: AppColors,
) -> Element {
    let me = crate::utils::matrix::my_user_id();
    let by_me = |key: &str| {
        me.as_deref().is_some_and(|me| {
            msg_like
                .reactions
                .get(key)
                .is_some_and(|by| by.keys().any(|u| u.as_str() == me))
        })
    };
    let reposted = by_me(ids::REPOST_REACTION);
    let count = |key: &str| msg_like.reactions.get(key).map_or(0, |by| by.len());
    let liked = me.as_deref().is_some_and(|me| {
        msg_like
            .reactions
            .get(ids::LIKE)
            .is_some_and(|by| by.keys().any(|u| u.as_str() == me))
    });
    let likes = count(ids::LIKE);
    let reposts = count(ids::REPOST_REACTION);
    let comments = msg_like
        .thread_summary
        .as_ref()
        .map_or(0, |t| t.num_replies);

    let like = {
        let target = event_id.map(|e| (room_id.to_string(), e.to_string()));
        action(
            freya_icons::lucide::thumbs_up(),
            counted(likes, if liked { "Liked" } else { "Like" }),
            liked,
            c,
            target.map(|(room_id, event_id)| {
                move || {
                    haptics::play(Haptic::Click);
                    feed::toggle_like(&room_id, &event_id);
                }
            }),
        )
    };
    let comment = action(
        freya_icons::lucide::message_circle(),
        counted(comments as usize, "Comment"),
        false,
        c,
        open,
    );
    // Public posts only: a repost copies the post to my followers.
    let repost = (reposted || repost::can_repost(room_id)).then(|| {
        let busy = *reposting.read();
        let target = event_id
            .filter(|_| !reposted && !busy)
            .map(|e| (room_id.to_string(), e.to_string()));
        action(
            freya_icons::lucide::repeat_2(),
            counted(
                reposts,
                if reposted {
                    "Reposted"
                } else if busy {
                    "Reposting…"
                } else {
                    "Repost"
                },
            ),
            reposted,
            c,
            target.map(|(room_id, event_id)| {
                move || {
                    haptics::play(Haptic::Click);
                    reposting.set(true);
                    repost_error.set(None);
                    let task =
                        crate::utils::on_tokio(repost::repost(room_id.clone(), event_id.clone()));
                    spawn(async move {
                        let result = task.await;
                        reposting.set(false);
                        match result {
                            Some(Ok(())) => {}
                            Some(Err(e)) => repost_error.set(Some(e)),
                            None => repost_error.set(Some("Couldn't repost".into())),
                        }
                    });
                }
            }),
        )
    });
    rect()
        .horizontal()
        .width(Size::fill())
        .cross_align(Alignment::Center)
        .spacing(4.)
        .child(like)
        .child(comment)
        .maybe_child(repost)
        // Reposts of a post that can't be reposted from here: the count.
        .maybe_child(
            (reposts > 0 && !reposted && !repost::can_repost(room_id)).then(|| {
                label()
                    .text(format!("{} {reposts}", ids::REPOST_REACTION))
                    .font_size(13.)
                    .color(c.on_surface_muted)
            }),
        )
        .into_element()
}

fn counted(n: usize, label: &str) -> String {
    if n == 0 {
        label.to_string()
    } else {
        format!("{label} · {n}")
    }
}

/// A pill-shaped action: icon and label, tinted when `active` (liked,
/// reposted); disabled without `on_press`.
fn action(
    icon: bytes::Bytes,
    text: String,
    active: bool,
    c: AppColors,
    on_press: Option<impl FnMut() + 'static>,
) -> Element {
    let color = if active {
        c.on_primary_container
    } else {
        c.on_surface_variant
    };
    let mut button = rect()
        .horizontal()
        .cross_align(Alignment::Center)
        .spacing(6.)
        .padding(Gaps::new(8., 12., 8., 10.))
        .corner_radius(18.)
        .maybe(active, |r| r.background(c.primary_container))
        .child(
            SvgViewer::new(icon)
                .width(Size::px(18.))
                .height(Size::px(18.))
                .color(color),
        )
        .child(label().text(text).font_size(13.).color(color));
    let Some(mut on_press) = on_press else {
        return button.into_element();
    };
    // Its own press: not the card's (which opens the post).
    button = button.on_press(move |e: Event<PressEventData>| {
        e.stop_propagation();
        on_press();
    });
    button.hoverable(Size::auto(), Size::auto(), 18.)
}
