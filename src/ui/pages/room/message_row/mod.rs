mod audio_message;
mod body;
mod content;
mod link_preview;
mod meta;
mod notices;
mod opening;
mod poll;
mod reactions;
mod receipts;
mod reply_quote;
pub(super) mod thread_summary;
mod video_frame;

use std::sync::Arc;

use freya::prelude::*;
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk_ui::timeline::{
    EventSendState, EventTimelineItem, Message, MsgLikeContent, MsgLikeKind, TimelineItem,
    TimelineItemContent, VirtualTimelineItem,
};
use tokio::sync::mpsc::UnboundedSender;

#[cfg(not(target_os = "android"))]
use crate::ui::components::use_fading;
use crate::ui::components::{Avatar, HoverableExt, UserPopupInfo};
use crate::utils::avatars::AvatarSource;
use crate::utils::const_values::AppColors;
use crate::utils::room_preview::reply_preview;
use crate::utils::timeline_media::forward_split;
use crate::utils::{format_time_of_day, id_color, use_app_colors};

use super::MsgAction;
use super::ui_ctx::{ReplyTo, RoomUiCtx, use_room_ui_ctx};
use crate::logging::RenderTimer;

/// Whether `item` draws a row (not an empty one): the read marker is only
/// kept above something shown, else "New messages" sits over nothing.
pub(super) fn shows_row(item: &TimelineItem) -> bool {
    let Some(event) = item.as_event() else {
        return false;
    };
    match event.content() {
        TimelineItemContent::MembershipChange(m) if notices::membership_text(m).is_some() => true,
        TimelineItemContent::MsgLike(msg_like) => matches!(
            msg_like.kind,
            MsgLikeKind::Message(_)
                | MsgLikeKind::Poll(_)
                | MsgLikeKind::Redacted
                | MsgLikeKind::UnableToDecrypt(_)
        ),
        _ => {
            crate::utils::prefs::SHOW_HIDDEN_EVENTS.get()
                && notices::hidden_event_text(event).is_some()
        }
    }
}
use content::{ContentCtx, message_content};
use meta::Meta;
use notices::{
    date_separator, hidden_event_text, membership_text, notice, placeholder, read_marker,
};
use reactions::reactions_row;
use receipts::{failed_send_row, read_receipts_row};
use reply_quote::Quote;
use thread_summary::thread_summary;

/// Where a message sits in a run of consecutive messages from one sender
/// (see `timeline_view::group_positions`): the avatar and time show on the
/// last one, the name on the first.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct GroupPosition {
    pub first: bool,
    pub last: bool,
}

/// Bubble corner radius, and the smaller one where bubbles of a group meet.
const BUBBLE_RADIUS: f32 = 18.;
const JOINED_RADIUS: f32 = 6.;
const AVATAR_SIZE: f32 = 32.;

/// Whether a tap on part of a message (image, reaction, avatar…) should act:
/// on Android not when it is the lift of a swipe-to-reply or a long press.
#[derive(Clone, Copy)]
pub(super) struct PressGuard {
    /// The row's swipe and long press; `None` outside a chat row (a post card).
    #[cfg(target_os = "android")]
    gesture: Option<super::message_gesture::MessageGesture>,
    /// In selection mode a tap selects the message instead.
    selecting: bool,
}

impl PressGuard {
    pub fn allows(&self) -> bool {
        if self.selecting {
            return false;
        }
        #[cfg(target_os = "android")]
        return self.gesture.is_none_or(|g| g.allows_press());
        #[cfg(not(target_os = "android"))]
        true
    }
}

#[derive(Clone)]
pub struct MessageRow {
    pub room_id: String,
    pub item: Arc<TimelineItem>,
    pub date_label: Option<String>,
    pub group: GroupPosition,
    pub my_user_id: Option<String>,
    pub action_tx: Arc<UnboundedSender<MsgAction>>,
    pub is_dm: bool,
}

impl PartialEq for MessageRow {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.item, &other.item)
            && self.date_label == other.date_label
            && self.group == other.group
            && self.is_dm == other.is_dm
            && Arc::ptr_eq(&self.action_tx, &other.action_tx)
    }
}

impl Component for MessageRow {
    fn render(&self) -> impl IntoElement {
        let _timer =
            RenderTimer::with_threshold("MessageRow", std::time::Duration::from_micros(200));
        let c = use_app_colors();
        let ui = use_room_ui_ctx();
        #[cfg(not(target_os = "android"))]
        let mut hovered = use_state(|| false);
        #[cfg(not(target_os = "android"))]
        let hover_bar_opacity = use_fading(hovered.read().then_some(()), 120).map(|(_, o)| o);
        #[cfg(target_os = "android")]
        let gesture = super::message_gesture::use_message_gesture();
        let selection = ui.selection.read().clone();
        let selecting = selection.is_some();
        let guard = PressGuard {
            #[cfg(target_os = "android")]
            gesture: Some(gesture),
            selecting,
        };

        // Optional children before the bubble are keyed: unkeyed ones pair by
        // position, so one appearing (a page loaded above moves the divider)
        // would remount the bubble and its images would blink.
        let date = self.date_label.clone().map(|d| {
            rect()
                .key("date")
                .width(Size::fill())
                .child(date_separator(d, c))
        });
        if let Some(VirtualTimelineItem::ReadMarker) = self.item.as_virtual() {
            return read_marker(c);
        }
        let Some(event) = self.item.as_event() else {
            return rect().into_element();
        };
        let with_date = |row: Element| {
            rect()
                .vertical()
                .width(Size::fill())
                .maybe_child(date.clone())
                .child(row)
                .into_element()
        };
        match event.content() {
            TimelineItemContent::MembershipChange(m) if membership_text(m).is_some() => {
                with_date(notice(membership_text(m).unwrap_or_default(), c))
            }
            TimelineItemContent::MsgLike(msg_like) => {
                let Some((bubble, quote)) = self.bubble(event, msg_like, ui, guard, c) else {
                    return rect().into_element();
                };
                let message = msg_like.as_message();
                let row = self.bubble_row(event, bubble, quote.is_some(), ui, guard);
                let readers = readers(event);
                let failed = matches!(
                    event.send_state(),
                    Some(EventSendState::SendingFailed { .. })
                );

                #[cfg(not(target_os = "android"))]
                let row = {
                    // Messages and polls (the menu has nothing for the rest).
                    let has_menu =
                        message.is_some() || matches!(msg_like.kind, MsgLikeKind::Poll(_));
                    let hover_bar = hover_bar_opacity.filter(|_| has_menu).map(|opacity| {
                        let bar = self.hover_bar(event, message.as_ref(), ui, c);
                        rect().key("hover-bar").opacity(opacity).child(bar)
                    });
                    let is_me = self.is_me(event);
                    let (row, bubble_col) = row;
                    rect()
                        .vertical()
                        .width(Size::fill())
                        .on_pointer_over(move |_| {
                            if !*hovered.peek() {
                                hovered.set(true);
                            }
                        })
                        .on_pointer_out(move |_| {
                            if *hovered.peek() {
                                hovered.set(false);
                            }
                        })
                        .maybe_child(quote)
                        // The toolbar on the inner side of the bubble.
                        .child(if is_me {
                            row.maybe_child(hover_bar).child(bubble_col)
                        } else {
                            row.child(bubble_col).maybe_child(hover_bar)
                        })
                };
                #[cfg(target_os = "android")]
                let row = {
                    let (row, bubble_col) = row;
                    let action_popup = ui.action_popup;
                    let item = self.item.clone();
                    let on_reply = message
                        .as_ref()
                        .filter(|_| !selecting)
                        .and_then(|m| reply_target(event, m))
                        .map(|reply_to| move || ui.reply(reply_to.clone()));
                    let event_id = event.event_id().map(|id| id.to_string());
                    let on_select = selecting.then(|| {
                        move || {
                            if let Some(event_id) = &event_id {
                                ui.toggle_selected(event_id);
                            }
                        }
                    });
                    rect().vertical().width(Size::fill()).child(
                        gesture.attach(
                            rect().width(Size::fill()),
                            // The quote moves with the bubble on a swipe.
                            rect()
                                .vertical()
                                .width(Size::fill())
                                .maybe_child(quote)
                                .child(row.child(bubble_col)),
                            c,
                            move || {
                                let mut action_popup = action_popup;
                                action_popup.set(Some(item.clone()))
                            },
                            on_reply,
                            on_select,
                        ),
                    )
                };

                let row = row
                    .maybe_child(failed.then(|| failed_send_row(event, guard, c)).flatten())
                    .maybe_child((!readers.is_empty()).then(|| {
                        read_receipts_row(
                            &readers,
                            &self.room_id,
                            self.item.clone(),
                            ui.detail_modal,
                            guard,
                            c,
                        )
                    }));
                with_date(selectable(row, event, selection.as_deref(), ui, c))
            }
            _ => match hidden_event_text(event)
                .filter(|_| crate::utils::prefs::SHOW_HIDDEN_EVENTS.get())
            {
                Some(text) => with_date(notice(text, c)),
                None => rect().into_element(),
            },
        }
    }
}

impl MessageRow {
    fn is_me(&self, event: &EventTimelineItem) -> bool {
        self.my_user_id.as_deref() == Some(event.sender().as_str())
    }

    /// The bubble with its reactions; `None` for message kinds not shown.
    fn bubble(
        &self,
        event: &EventTimelineItem,
        msg_like: &MsgLikeContent,
        ui: RoomUiCtx,
        guard: PressGuard,
        c: AppColors,
    ) -> Option<(Element, Option<Element>)> {
        let is_me = self.is_me(event);
        let group = self.group;
        let sender_name = crate::utils::room_preview::sender_name(event);
        let event_id = event.event_id().map(|id| id.to_string());
        let muted = if is_me {
            c.timestamp_me
        } else {
            c.on_surface_muted
        };
        let (content, message) = match &msg_like.kind {
            MsgLikeKind::Message(message) => (
                message_content(
                    message.msgtype(),
                    ContentCtx {
                        room_id: &self.room_id,
                        item_key: event_id
                            .clone()
                            .or_else(|| event.transaction_id().map(|id| id.to_string()))
                            .unwrap_or_default(),
                        uploading: match event.send_state() {
                            Some(EventSendState::NotSentYet { progress }) => {
                                Some(progress.as_ref().map(|p| {
                                    p.progress.current as f32 / p.progress.total.max(1) as f32
                                }))
                            }
                            _ => None,
                        },
                        sender_name: &sender_name,
                        is_me,
                        image_viewer: ui.image_viewer,
                        guard,
                        media_w: content::MEDIA_W,
                        caption_inset: 12.,
                    },
                    c,
                )?,
                Some(message),
            ),
            MsgLikeKind::Poll(poll) => {
                let tx = self.action_tx.clone();
                let on_vote: poll::OnVote = std::rc::Rc::new(move |poll_id, answers| {
                    let _ = tx.send(MsgAction::Vote { poll_id, answers });
                });
                (
                    poll::poll_content(
                        poll::PollCtx {
                            poll,
                            event_id: event_id.clone(),
                            my_user_id: self.my_user_id.as_deref(),
                            is_me,
                            on_vote,
                            guard,
                            width: Size::px(poll::POLL_W),
                        },
                        c,
                    ),
                    None,
                )
            }
            MsgLikeKind::Redacted => (
                placeholder(freya_icons::lucide::trash_2(), "Message deleted", muted),
                None,
            ),
            MsgLikeKind::UnableToDecrypt(_) => (
                placeholder(
                    freya_icons::lucide::lock(),
                    "Unable to decrypt this message",
                    muted,
                ),
                None,
            ),
            _ => return None,
        };
        let msgtype = message.map(|m| m.msgtype());
        // Bridged from a forward: marked compactly, the marker kept out of the body.
        let forwarded = message.is_some_and(|m| forward_split(m.msgtype()).0);
        let reply = msg_like
            .in_reply_to
            .as_ref()
            .map(|reply| Quote::new(reply).render(&self.room_id, is_me, guard, c));

        let pending_or_failed = matches!(
            event.send_state(),
            Some(EventSendState::NotSentYet { .. } | EventSendState::SendingFailed { .. })
        );
        // One time per group, on its last bubble; a send problem always shows.
        let show_meta = group.last || pending_or_failed;
        let shows_name = !is_me && !self.is_dm && group.first;
        // Images and video pictures fill their bubble edge to edge; the text
        // around them keeps padding.
        let edge_to_edge = match msgtype {
            Some(MessageType::Image(_)) => true,
            Some(MessageType::Video(v)) => content::video_has_picture(v),
            _ => false,
        };
        // A caption under the picture.
        let has_caption = match msgtype {
            Some(msgtype @ MessageType::Image(img)) => crate::utils::timeline_media::caption(
                forward_split(msgtype).1,
                img.filename.as_deref(),
            )
            .is_some(),
            Some(msgtype @ MessageType::Video(v)) => crate::utils::timeline_media::caption(
                forward_split(msgtype).1,
                v.filename.as_deref(),
            )
            .is_some(),
            _ => false,
        };
        // Nothing but the picture: no bubble around it, the time over its corner.
        let media_only = edge_to_edge && !has_caption && !shows_name && !forwarded;
        let padded = move |el: Rect| {
            if edge_to_edge {
                el.padding(Gaps::new(6., 12., 0., 12.))
            } else {
                el
            }
        };
        let meta = show_meta.then(|| {
            let meta = Meta {
                timestamp: format_time_of_day(event.timestamp()),
                edited: message.is_some_and(Message::is_edited),
                mine: is_me.then(|| !readers(event).is_empty()),
                send_state: event.send_state().cloned(),
            }
            .render(media_only, c);
            if media_only {
                // On a dark pill over the image's bottom right corner.
                rect()
                    .position(Position::new_absolute().bottom(6.).right(6.))
                    // Above the image, which is nested deeper (layers add up).
                    .layer(100)
                    .padding(Gaps::new(2., 8., 2., 8.))
                    .corner_radius(10.)
                    .background((0u8, 0u8, 0u8, 140u8))
                    .child(meta)
            } else {
                padded(meta)
            }
        });

        let corner = |open: bool| if open { BUBBLE_RADIUS } else { JOINED_RADIUS };
        let (top_inner, bottom_inner) = (corner(group.first), corner(group.last));
        // The corners on the sender's side are smaller where bubbles join.
        let radius = if is_me {
            CornerRadius::new(BUBBLE_RADIUS, top_inner, bottom_inner, BUBBLE_RADIUS)
        } else {
            CornerRadius::new(top_inner, BUBBLE_RADIUS, BUBBLE_RADIUS, bottom_inner)
        };
        let bubble = rect()
            .vertical()
            .max_width(Size::percent(82.))
            .padding(if media_only {
                Gaps::new_all(0.)
            } else if edge_to_edge {
                // Room under the caption or time; the picture itself reaches
                // the bubble's bottom edge.
                let text_below = has_caption || meta.is_some();
                Gaps::new(0., 0., if text_below { 6. } else { 0. }, 0.)
            } else {
                Gaps::new(8., 12., 8., 12.)
            })
            .corner_radius(radius)
            .maybe(!media_only, |b| {
                b.background(if is_me {
                    c.bubble_me_bg
                } else {
                    c.surface_container
                })
            })
            .maybe(edge_to_edge, |b| b.overflow(Overflow::Clip))
            .spacing(2.)
            .maybe_child(shows_name.then(|| {
                padded(
                    rect().key("name").child(
                        label()
                            .text(sender_name.clone())
                            .font_size(12.)
                            .font_weight(FontWeight::BOLD)
                            .color(id_color(event.sender().as_str())),
                    ),
                )
            }))
            .maybe_child(forwarded.then(|| padded(forwarded_label(muted))))
            .child(content)
            .maybe_child(meta);

        let reactions = super::reactions(&msg_like.reactions, self.my_user_id.as_deref());
        // A thread's own page shows its replies instead.
        let thread = match (&msg_like.thread_summary, &event_id) {
            (Some(summary), Some(root)) if !ui.in_thread => {
                thread_summary(&self.room_id, root, summary, guard, c)
            }
            _ => None,
        };
        let mut action_popup = ui.action_popup;
        let item = self.item.clone();
        let align = if is_me {
            Alignment::End
        } else {
            Alignment::Start
        };
        Some((
            rect()
                .vertical()
                .on_secondary_down(move |_| action_popup.set(Some(item.clone())))
                .main_align(align.clone())
                .cross_align(align)
                .child(bubble)
                .maybe_child(
                    (!reactions.is_empty())
                        .then(|| reactions_row(&reactions, event_id, &self.action_tx, guard, c)),
                )
                .maybe_child(thread)
                .into_element(),
            reply.map(|quote| self.quote_row(event, quote)),
        ))
    }

    /// The quote line above the bubble, lined up with the bubble's edge.
    fn quote_row(&self, event: &EventTimelineItem, quote: Element) -> Element {
        let is_me = self.is_me(event);
        // Others' bubbles start after the avatar column (group rooms).
        let avatar_column = if is_me || self.is_dm {
            0.
        } else {
            AVATAR_SIZE + 8.
        };
        rect()
            // Keyed: a reply's details load late, and the bubble after it must not remount.
            .key("quote")
            .horizontal()
            .width(Size::fill())
            .padding(Gaps::new(
                if self.group.first { 6. } else { 2. },
                8.,
                0.,
                8. + avatar_column,
            ))
            .main_align(if is_me {
                Alignment::End
            } else {
                Alignment::Start
            })
            .child(quote)
            .into_element()
    }

    /// The row holding the bubble: the sender's avatar on a group's last
    /// bubble in group rooms. Returns `(row, bubble)` for the platform to
    /// place its extras.
    fn bubble_row(
        &self,
        event: &EventTimelineItem,
        bubble: Element,
        quoted: bool,
        ui: RoomUiCtx,
        guard: PressGuard,
    ) -> (Rect, Element) {
        let is_me = self.is_me(event);
        let group = self.group;
        let row = rect()
            .horizontal()
            .width(Size::fill())
            // A group's bubbles sit close; groups get a gap between them
            // (above the quote line, when there is one: its connector meets
            // the bubble).
            .padding(Gaps::new(
                match (quoted, group.first) {
                    (true, _) => 0.,
                    (false, true) => 6.,
                    (false, false) => 1.,
                },
                8.,
                1.,
                8.,
            ))
            .spacing(8.)
            .cross_align(Alignment::End)
            .main_align(if is_me {
                Alignment::End
            } else {
                Alignment::Start
            });
        if is_me || self.is_dm {
            return (row, bubble);
        }
        if !group.last {
            // Avatar only on a group's last bubble; keep its column aligned.
            return (row.child(rect().width(Size::px(AVATAR_SIZE))), bubble);
        }
        let name = crate::utils::room_preview::sender_name(event);
        let user_id = event.sender().to_string();
        let source = AvatarSource::member(&self.room_id, &user_id);
        let popup = UserPopupInfo {
            user_id: user_id.clone(),
            display_name: name.clone(),
            avatar: Some(source.clone()),
        };
        let mut user_popup = ui.user_popup;
        let avatar = rect()
            .overflow(Overflow::Clip)
            .corner_radius(AVATAR_SIZE / 2.)
            .on_press(move |_| {
                if guard.allows() {
                    user_popup.set(Some(popup.clone()));
                }
            })
            .child(Avatar {
                size: AVATAR_SIZE,
                source: Some(source),
                name,
                color: id_color(&user_id),
            })
            .hoverable(Size::auto(), Size::auto(), AVATAR_SIZE / 2.);
        (row.child(avatar), bubble)
    }

    /// Desktop toolbar beside a hovered bubble: quick reactions, reply, more.
    #[cfg(not(target_os = "android"))]
    fn hover_bar(
        &self,
        event: &EventTimelineItem,
        message: Option<&Message>,
        ui: RoomUiCtx,
        c: AppColors,
    ) -> Element {
        let tx = self.action_tx.clone();
        let event_id = event.event_id().map(|id| id.to_string());
        let reply_to = message.and_then(|m| reply_target(event, m));
        let item = self.item.clone();
        let mut action_popup = ui.action_popup;
        let mut react_picker = ui.react_picker;
        let picker_target = event.event_id().map(|id| id.to_string());
        super::message_hover_bar::hover_bar(
            c,
            move |key| {
                if let Some(event_id) = event_id.clone() {
                    let _ = tx.send(MsgAction::React { event_id, key });
                }
            },
            move || {
                if let Some(reply_to) = reply_to.clone() {
                    ui.reply(reply_to);
                }
            },
            move || action_popup.set(Some(item.clone())),
            move || react_picker.set(picker_target.clone()),
        )
    }
}

const CHECK_SIZE: f32 = 22.;

/// The row in selection mode: a check circle at its leading edge, tinted
/// when selected. Same structure either way, so entering the mode doesn't
/// remount the bubble.
fn selectable(
    row: Rect,
    event: &EventTimelineItem,
    selection: Option<&[String]>,
    ui: RoomUiCtx,
    c: AppColors,
) -> Element {
    let event_id = event.event_id().map(|id| id.to_string());
    let selected = selection.is_some_and(|ids| {
        event_id
            .as_ref()
            .is_some_and(|id| ids.iter().any(|s| s == id))
    });
    let check = selection.map(|_| {
        let icon = if selected {
            freya_icons::lucide::circle_check()
        } else {
            freya_icons::lucide::circle()
        };
        rect()
            .padding(Gaps::new(0., 0., 0., 12.))
            .child(
                SvgViewer::new(icon)
                    .color(if selected {
                        c.primary
                    } else {
                        c.on_surface_variant
                    })
                    .width(Size::px(CHECK_SIZE))
                    .height(Size::px(CHECK_SIZE)),
            )
            .into_element()
    });
    let wrapper = rect()
        .horizontal()
        .width(Size::fill())
        .content(Content::Flex)
        .cross_align(Alignment::Center)
        .maybe(selected, |r| {
            r.background((c.primary.0, c.primary.1, c.primary.2, 40u8))
        })
        .child(crate::ui::components::slot(check))
        .child(rect().width(Size::flex(1.)).child(row));
    // Android taps go through the row's gesture (`MessageGesture::attach`).
    #[cfg(not(target_os = "android"))]
    let wrapper = wrapper.maybe(selection.is_some(), |r| {
        r.on_press(move |_| {
            if let Some(event_id) = &event_id {
                ui.toggle_selected(event_id);
            }
        })
    });
    #[cfg(target_os = "android")]
    let _ = (event_id, ui);
    wrapper.into_element()
}

/// "↷ Forwarded", one small line.
fn forwarded_label(color: (u8, u8, u8)) -> Rect {
    rect()
        .horizontal()
        .cross_align(Alignment::Center)
        .spacing(4.)
        .child(
            SvgViewer::new(freya_icons::lucide::forward())
                .color(color)
                .width(Size::px(12.))
                .height(Size::px(12.)),
        )
        .child(
            label()
                .text("Forwarded")
                .font_size(12.)
                .font_slant(FontSlant::Italic)
                .color(color),
        )
}

/// What the composer quotes when replying to `message`.
pub(super) fn reply_target(event: &EventTimelineItem, message: &Message) -> Option<ReplyTo> {
    Some(ReplyTo {
        event_id: event.event_id()?.to_string(),
        sender: crate::utils::room_preview::sender_name(event),
        body: reply_preview(message.msgtype()),
    })
}

/// Who else read up to this event.
fn readers(event: &EventTimelineItem) -> Vec<String> {
    event
        .read_receipts()
        .keys()
        .filter(|uid| *uid != event.sender())
        .map(|uid| uid.to_string())
        .collect()
}

/// A poll posted outside the timeline (a feed card), full width; a tap on
/// an answer calls `on_vote(poll event id, answer ids)`.
pub(crate) fn post_poll(
    poll: &matrix_sdk_ui::timeline::PollState,
    event_id: Option<String>,
    on_vote: impl Fn(String, Vec<String>) + 'static,
    c: AppColors,
) -> Element {
    let me = crate::utils::matrix::my_user_id();
    poll::poll_content(
        poll::PollCtx {
            poll,
            event_id,
            my_user_id: me.as_deref(),
            is_me: false,
            on_vote: std::rc::Rc::new(on_vote),
            guard: PressGuard {
                #[cfg(target_os = "android")]
                gesture: None,
                selecting: false,
            },
            width: Size::fill(),
        },
        c,
    )
}

/// A post's content outside the timeline (a feed card): the same text,
/// images, files… as a received message, pictures `media_w` wide. A tapped
/// image sets `image_viewer` to its key, like in a room.
pub(crate) fn post_content(
    msgtype: &MessageType,
    room_id: &str,
    item_key: String,
    sender_name: &str,
    image_viewer: State<Option<String>>,
    media_w: f32,
    c: AppColors,
) -> Option<Element> {
    message_content(
        msgtype,
        ContentCtx {
            room_id,
            item_key,
            uploading: None,
            sender_name,
            is_me: false,
            image_viewer,
            guard: PressGuard {
                #[cfg(target_os = "android")]
                gesture: None,
                selecting: false,
            },
            media_w,
            caption_inset: 0.,
        },
        c,
    )
}
