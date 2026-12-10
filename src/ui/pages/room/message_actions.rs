//! A message's actions (long press, right click, "more"): quick reactions on
//! top, then reply, copy, edit… A bottom sheet on Android, a popup elsewhere.

use std::sync::Arc;

use freya::prelude::*;
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk_ui::timeline::{MsgLikeKind, TimelineItem};
use tokio::sync::mpsc::UnboundedSender;

use crate::ui::components::{HoverableExt, ListItem, adaptive_sheet};
use crate::utils::bookmarks::BookmarkEntry;
use crate::utils::const_values::AppColors;
use crate::utils::haptics::{self, Haptic};
use crate::utils::room_preview::{reply_preview, sender_name};

use super::message_row::reply_target;
use super::ui_ctx::{Editing, RoomUiCtx};
use super::{MsgAction, reactions};

const QUICK_REACTIONS: &[&str] = &["👍", "❤️", "😂", "😮", "😢", "🎉"];
/// At most this many emojis in the row (the message's own reactions first),
/// then the button opening every emoji.
const MAX_REACTIONS: usize = 6;
const EMOJI_BUTTON: f32 = 46.;

struct Action {
    icon: Bytes,
    label: &'static str,
    destructive: bool,
    run: Box<dyn FnMut()>,
}

/// The open menu, if any (`ui.action_popup`).
pub(super) fn message_actions(
    ui: RoomUiCtx,
    room_id: &str,
    room_name: &str,
    my_user_id: Option<&str>,
    action_tx: Arc<UnboundedSender<MsgAction>>,
    c: AppColors,
) -> Option<Element> {
    let item: Arc<TimelineItem> = ui.action_popup.read().clone()?;
    let event = item.as_event()?;
    let message = event.content().as_message().cloned();
    let poll = event.content().as_msglike().and_then(|m| match &m.kind {
        MsgLikeKind::Poll(poll) => Some(poll.results()),
        _ => None,
    });
    if message.is_none() && poll.is_none() {
        return None;
    }
    // What the sheet's header and a bookmark show.
    let preview_text = match (&message, &poll) {
        (Some(message), _) => reply_preview(message.msgtype()),
        (None, Some(poll)) => format!("📊 {}", poll.question),
        (None, None) => String::new(),
    };
    let mut open = ui.action_popup;
    let event_id = event.event_id().map(|id| id.to_string());
    let is_me = my_user_id == Some(event.sender().as_str());
    let reactions = event
        .content()
        .as_msglike()
        .map(|m| reactions(&m.reactions, my_user_id))
        .unwrap_or_default();

    // ── Emoji row: the message's reactions, then the quick ones ────────────
    let mut emojis: Vec<(String, bool)> = reactions
        .iter()
        .map(|r| (r.key.clone(), r.reacted_by_me))
        .collect();
    for quick in QUICK_REACTIONS {
        if !emojis.iter().any(|(key, _)| key == quick) {
            emojis.push((quick.to_string(), false));
        }
    }
    emojis.truncate(MAX_REACTIONS);
    let more_emojis = {
        let event_id = event_id.clone();
        let mut picker = ui.react_picker;
        rect().width(Size::flex(1.)).center().child(
            rect()
                .center()
                .width(Size::px(EMOJI_BUTTON))
                .height(Size::px(EMOJI_BUTTON))
                .corner_radius(EMOJI_BUTTON / 2.)
                .background(c.surface_container)
                .on_press(move |_| {
                    open.set(None);
                    picker.set(event_id.clone());
                })
                .child(
                    SvgViewer::new(freya_icons::lucide::smile_plus())
                        .color(c.on_surface_variant)
                        .width(Size::px(22.))
                        .height(Size::px(22.)),
                )
                .hoverable(
                    Size::px(EMOJI_BUTTON),
                    Size::px(EMOJI_BUTTON),
                    EMOJI_BUTTON / 2.,
                ),
        )
    };
    let emoji_row = {
        let event_id = event_id.clone();
        let tx = action_tx.clone();
        rect()
            .horizontal()
            .width(Size::fill())
            .content(Content::Flex)
            .padding(Gaps::new(4., 12., 12., 12.))
            .children(emojis.into_iter().map(move |(key, mine)| {
                let (event_id, tx, shown) = (event_id.clone(), tx.clone(), key.clone());
                rect()
                    .width(Size::flex(1.))
                    .center()
                    .child(
                        rect()
                            .center()
                            .width(Size::px(EMOJI_BUTTON))
                            .height(Size::px(EMOJI_BUTTON))
                            .corner_radius(EMOJI_BUTTON / 2.)
                            .background(if mine {
                                c.primary_container
                            } else {
                                c.surface_container
                            })
                            .maybe(mine, |r| r.border(Border::new().fill(c.primary).width(2.)))
                            .on_press(move |_| {
                                haptics::play(Haptic::Click);
                                if let Some(event_id) = event_id.clone() {
                                    let _ = tx.send(MsgAction::React {
                                        event_id,
                                        key: key.clone(),
                                    });
                                }
                                open.set(None);
                            })
                            .child(label().text(shown).font_size(22.))
                            .hoverable(
                                Size::px(EMOJI_BUTTON),
                                Size::px(EMOJI_BUTTON),
                                EMOJI_BUTTON / 2.,
                            ),
                    )
                    .into_element()
            }))
            .child(more_emojis)
    };

    // ── Actions ─────────────────────────────────────────────────────────────
    let mut actions = vec![];
    if let Some(reply_to) = message.as_ref().and_then(|m| reply_target(event, m)) {
        actions.push(Action {
            icon: freya_icons::lucide::reply(),
            label: "Reply",
            destructive: false,
            run: Box::new(move || ui.reply(reply_to.clone())),
        });
    }
    // Not from a thread's page, nor for a reply already in a thread.
    let in_a_thread = event
        .content()
        .as_msglike()
        .is_some_and(|m| m.thread_root.is_some());
    if !ui.in_thread
        && !in_a_thread
        && let Some(root) = event_id.clone()
    {
        let room_id = room_id.to_string();
        actions.push(Action {
            icon: freya_icons::lucide::messages_square(),
            label: "Reply in thread",
            destructive: false,
            run: Box::new(move || {
                crate::ui::pages::thread::reply_in_thread(room_id.clone(), root.clone())
            }),
        });
    }
    let text = match message.as_ref().map(|m| m.msgtype()) {
        Some(MessageType::Text(t)) => Some(t.body.clone()),
        Some(MessageType::Notice(n)) => Some(n.body.clone()),
        Some(MessageType::Emote(e)) => Some(e.body.clone()),
        _ => None,
    };
    if let Some(text) = text.clone() {
        actions.push(Action {
            icon: freya_icons::lucide::copy(),
            label: "Copy text",
            destructive: false,
            run: Box::new(move || {
                Clipboard::set_text_deferred(text.clone());
            }),
        });
    }
    if let Some(message) = &message {
        let mut forward = ui.forward;
        let msgtype = message.msgtype().clone();
        actions.push(Action {
            icon: freya_icons::lucide::forward(),
            label: "Forward",
            destructive: false,
            run: Box::new(move || forward.set(Some(vec![msgtype.clone()]))),
        });
    }
    #[cfg(target_os = "android")]
    if let Some(message) = &message {
        let picked = super::message_ops::Picked {
            sender_id: event.sender().to_string(),
            sender: sender_name(event),
            msgtype: message.msgtype().clone(),
        };
        actions.push(Action {
            icon: freya_icons::lucide::share_2(),
            label: "Share",
            destructive: false,
            run: Box::new(move || super::message_ops::share(vec![picked.clone()], ui.scope)),
        });
    }
    if matches!(
        message.as_ref().map(|m| m.msgtype()),
        Some(MessageType::Image(_) | MessageType::Video(_))
    ) {
        let room_id = room_id.to_string();
        actions.push(Action {
            icon: freya_icons::lucide::images(),
            label: "All media",
            destructive: false,
            run: Box::new(move || {
                crate::app::navigation::push(crate::Route::RoomMediaPage {
                    room_id: room_id.clone(),
                })
            }),
        });
    }
    if is_me
        && let (Some(event_id), Some(MessageType::Text(t))) =
            (event_id.clone(), message.as_ref().map(|m| m.msgtype()))
    {
        let mut editing = ui.editing;
        let body = t.body.clone();
        actions.push(Action {
            icon: freya_icons::lucide::pencil(),
            label: "Edit",
            destructive: false,
            run: Box::new(move || {
                editing.set(Some(Editing {
                    event_id: event_id.clone(),
                    body: body.clone(),
                }))
            }),
        });
    }
    if let Some(event_id) = event_id.clone() {
        let mut bookmark_picker = ui.bookmark_picker;
        let (room_id, room_name) = (room_id.to_string(), room_name.to_string());
        let (sender, preview) = (sender_name(event), preview_text.clone());
        actions.push(Action {
            icon: freya_icons::lucide::bookmark(),
            label: "Bookmark",
            destructive: false,
            run: Box::new(move || {
                let added_ts_ms = crate::utils::now_ms();
                bookmark_picker.set(Some(BookmarkEntry {
                    room_id: room_id.clone(),
                    event_id: event_id.clone(),
                    room_name: room_name.clone(),
                    sender_display: sender.clone(),
                    message_preview: preview.clone(),
                    added_ts_ms,
                }));
            }),
        });
    }
    if let Some(event_id) = event_id.clone()
        && ui.rights.read().can_pin
    {
        let pinned = super::message_ops::is_pinned(room_id, &event_id);
        let room_id = room_id.to_string();
        actions.push(Action {
            icon: if pinned {
                freya_icons::lucide::pin_off()
            } else {
                freya_icons::lucide::pin()
            },
            label: if pinned { "Unpin" } else { "Pin" },
            destructive: false,
            run: Box::new(move || {
                super::message_ops::set_pinned(ui, room_id.clone(), event_id.clone(), !pinned)
            }),
        });
    }
    // The creator closes an open poll: results become final.
    if is_me
        && let (Some(poll_id), Some(poll)) = (event_id.clone(), &poll)
        && poll.end_time.is_none()
    {
        let (tx, question) = (action_tx.clone(), poll.question.clone());
        actions.push(Action {
            icon: freya_icons::lucide::circle_stop(),
            label: "End poll",
            destructive: false,
            run: Box::new(move || {
                let _ = tx.send(MsgAction::EndPoll {
                    poll_id: poll_id.clone(),
                    question: question.clone(),
                });
            }),
        });
    }
    if let Some(event_id) = event_id.clone() {
        actions.push(Action {
            icon: freya_icons::lucide::list_checks(),
            label: "Select",
            destructive: false,
            run: Box::new(move || ui.toggle_selected(&event_id)),
        });
    }
    {
        let mut detail_modal = ui.detail_modal;
        let item = item.clone();
        actions.push(Action {
            icon: freya_icons::lucide::info(),
            label: "Details",
            destructive: false,
            run: Box::new(move || detail_modal.set(Some(item.clone()))),
        });
    }
    if is_me && let Some(event_id) = event_id {
        let mut confirm_delete = ui.confirm_delete;
        actions.push(Action {
            icon: freya_icons::lucide::trash_2(),
            label: "Delete",
            destructive: true,
            run: Box::new(move || confirm_delete.set(Some(event_id.clone()))),
        });
    }

    let rows = actions.into_iter().map(move |mut action| {
        let color = if action.destructive {
            c.error
        } else {
            c.on_surface
        };
        ListItem::with_headline(
            label()
                .width(Size::fill())
                .text(action.label)
                .font_size(15.)
                .color(color),
        )
        .leading(
            SvgViewer::new(action.icon)
                .color(if action.destructive {
                    c.error
                } else {
                    c.on_surface_variant
                })
                .width(Size::px(22.))
                .height(Size::px(22.)),
        )
        .on_press(move |_| {
            // Closed first: an action may open another overlay.
            open.set(None);
            (action.run)();
        })
        .into_element()
    });

    // The pressed message, as the sheet hides it.
    let sender = sender_name(event);
    let preview = rect()
        .vertical()
        .width(Size::fill())
        .spacing(2.)
        .padding(Gaps::new(0., 20., 8., 20.))
        .child(
            label()
                .text(sender)
                .font_size(13.)
                .font_weight(FontWeight::MEDIUM)
                .color(crate::utils::id_color(event.sender().as_str())),
        )
        .child(
            label()
                .width(Size::fill())
                .text(preview_text.clone())
                .max_lines(2)
                .text_overflow(TextOverflow::Ellipsis)
                .font_size(14.)
                .color(c.on_surface_variant),
        );

    Some(adaptive_sheet(
        c,
        None,
        move || open.set(None),
        [preview.into_element(), emoji_row.into_element()]
            .into_iter()
            .chain(rows.map(IntoElement::into_element)),
    ))
}
