mod bookmark_picker_overlay;
mod composer;
mod detail_modal;
mod focus;
mod forward_picker;
mod invite_mutual_rooms;
mod invite_view;
mod jump_to_latest;
mod message_actions;
#[cfg(target_os = "android")]
mod message_gesture;
#[cfg(not(target_os = "android"))]
mod message_hover_bar;
mod message_ops;
mod message_row;
/// The composer's text lines and soft keyboard bridge, shared with the note editor.
pub(crate) use composer::{compose_line::ComposeLine, ime::use_composer_ime};
pub(crate) use message_row::{post_content, post_poll};
pub(crate) use room_feed_view::use_room_feed_view;
mod outgoing;
mod pinned_banner;
mod room_app_bar;
mod room_feed_view;
mod room_start_banner;
mod timeline_header;
mod timeline_row;
mod timeline_task;
mod timeline_view;
mod typing_indicator;
mod ui_ctx;
mod use_room_timeline;
mod viewer_host;

use std::rc::Rc;

use freya::prelude::*;

use bookmark_picker_overlay::BookmarkPickerOverlay;
use composer::ComposeBar;
use focus::take_focus_event;
use forward_picker::ForwardPicker;
use invite_view::InviteView;
use matrix_sdk::RoomState;
use message_actions::message_actions;
use pinned_banner::PinnedBanner;
use room_app_bar::RoomAppBar;
use timeline_task::{MsgAction, TimelineMode};
use timeline_view::TimelineView;
use typing_indicator::TypingIndicator;
use ui_ctx::{RoomUiCtx, use_load_rights, use_provide_conversation_ctx};
use use_room_timeline::use_room_timeline;
use viewer_host::ViewerHost;

use crate::logging::{PERF, RenderTimer};
use crate::ui::components::{Snackbar, UserPopupOverlay, confirm_dialog, slot};
use crate::utils::matrix::{get_room, my_user_id};
use crate::utils::use_app_colors;
use crate::utils::use_watch_tick;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct ReactionSender {
    pub user_id: String,
    pub display: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Reaction {
    pub key: String,
    pub count: usize,
    pub reacted_by_me: bool,
    pub senders: Vec<ReactionSender>,
}

/// One [`Reaction`] per emoji of a timeline event; `me` marks ours.
pub(super) fn reactions(
    by_key: &matrix_sdk_ui::timeline::ReactionsByKeyBySender,
    me: Option<&str>,
) -> Vec<Reaction> {
    by_key
        .iter()
        .map(|(key, senders)| Reaction {
            key: key.clone(),
            count: senders.len(),
            reacted_by_me: me.is_some_and(|me| senders.keys().any(|uid| uid.as_str() == me)),
            senders: senders
                .iter()
                .map(|(uid, info)| ReactionSender {
                    display: uid.localpart().to_string(),
                    user_id: uid.to_string(),
                    timestamp: crate::utils::format_timestamp(info.timestamp),
                })
                .collect(),
        })
        .collect()
}

/// A room, or its invite screen while the invite is pending.
#[derive(PartialEq)]
pub struct RoomPage {
    pub room_id: String,
}

impl Component for RoomPage {
    fn render(&self) -> impl IntoElement {
        // Keyed: a room → room navigation reuses the page, and its hooks
        // (timeline, subscription, invite state) would keep the previous room.
        rect().key(&self.room_id).expanded().child(RoomScreen {
            room_id: self.room_id.clone(),
        })
    }
}

#[derive(PartialEq)]
struct RoomScreen {
    room_id: String,
}

impl Component for RoomScreen {
    fn render(&self) -> impl IntoElement {
        // Sync ticks catch invites accepted or declined on another device.
        let _sync = use_watch_tick(crate::SYNC_RX.get().expect("not initialized"));
        let joined = use_state(|| false);
        let is_invite = !*joined.read()
            && get_room(&self.room_id).is_some_and(|r| r.state() == RoomState::Invited);
        if is_invite {
            InviteView {
                room_id: self.room_id.clone(),
                joined,
            }
            .into_element()
        } else {
            RoomView {
                room_id: self.room_id.clone(),
                thread_root: None,
            }
            .into_element()
        }
    }
}

/// A joined room: app bar, timeline, composer, and their overlays.
/// Timeline updates re-render `TimelineView`, not this component.
/// With `thread_root`, one of its threads (the thread page): a timeline
/// focused on the thread, whose sends land in it.
#[derive(PartialEq)]
pub(crate) struct RoomView {
    pub room_id: String,
    pub thread_root: Option<String>,
}

impl Component for RoomView {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let room_id = self.room_id.clone();

        let _timer = RenderTimer::new("RoomView");
        use_hook(|| tracing::debug!(target: PERF, room_id, "mount RoomView"));

        let thread_root = self.thread_root.clone();
        let in_thread = thread_root.is_some();
        use_hook(|| crate::utils::sync::subscribe_room(&room_id).map(Rc::new));
        let mode = use_hook(|| match &thread_root {
            Some(root) => TimelineMode::Thread(root.clone()),
            None => match take_focus_event(&room_id) {
                Some(event_id) => TimelineMode::Event(event_id),
                None => TimelineMode::Live,
            },
        });
        let timeline = use_room_timeline(&room_id, mode.clone());
        let thread_latest = timeline.state.thread_latest;
        use_provide_context(|| message_row::thread_summary::ThreadLatestCtx(thread_latest));
        let scroll_controller = use_scroll_controller(|| ScrollConfig {
            default_vertical_position: if matches!(mode, TimelineMode::Event(_)) {
                ScrollPosition::Start
            } else {
                ScrollPosition::End
            },
            vertical_anchor: ScrollAnchor::Bottom,
            ..Default::default()
        });
        let ui = use_provide_conversation_ctx(scroll_controller, in_thread);
        use_load_rights(ui, &room_id);
        // "Reply in thread": the composer takes the keyboard once mounted.
        use_hook(|| {
            if thread_root
                .as_deref()
                .is_some_and(crate::ui::pages::thread::take_compose_request)
            {
                let mut compose_focus = ui.compose_focus;
                spawn(async move { *compose_focus.write() += 1 });
            }
        });
        // The back gesture leaves selection mode first.
        crate::app::navigation::use_back_handler(move |back| {
            let mut selection = ui.selection;
            let selecting = selection.peek().is_some();
            if selecting && back == crate::app::navigation::Back::Handle {
                selection.set(None);
            }
            selecting
        });
        // Tinted while messages are scrolled under the bar.
        crate::ui::components::use_app_bar_tint(scroll_controller);

        let name = timeline.state.room_name.read().clone();
        let me = my_user_id();
        // The viewer covers the room instead of replacing it: the composer
        // (and its unsaved text) stays mounted underneath.
        let viewer = ui.image_viewer.read().is_some().then(|| ViewerHost {
            timeline: timeline.clone(),
            selected_key: ui.image_viewer,
        });

        rect()
            .expanded()
            .vertical()
            .content(Content::Flex)
            .background(c.surface)
            .child(detail_modal::DetailModalOverlay {
                modal: ui.detail_modal,
                room_id: room_id.clone(),
            })
            .child(UserPopupOverlay {
                open: ui.user_popup,
            })
            // Slots: these come and go before the timeline, which must not remount.
            .child(slot(message_actions(
                ui,
                &room_id,
                &name,
                me.as_deref(),
                timeline.handle.actions(),
                c,
            )))
            .child(slot(delete_confirm(ui, timeline.handle.actions())))
            .child(slot(react_picker(ui, timeline.handle.actions())))
            .child(BookmarkPickerOverlay {
                pending: ui.bookmark_picker,
            })
            .child(ForwardPicker)
            .child(RoomAppBar {
                room_id: room_id.clone(),
                thread: in_thread,
                name: name.clone(),
                is_dm: timeline.state.is_dm,
                typing: timeline.state.typing_users,
                messages: timeline.state.messages,
                action_tx: timeline.handle.actions(),
            })
            .child(slot((!in_thread).then(|| {
                PinnedBanner {
                    room_id: room_id.clone(),
                }
                .into_element()
            })))
            .child(TimelineView {
                room_id: room_id.clone(),
                timeline: timeline.clone(),
                scroll_controller,
            })
            .child(Snackbar {
                message: timeline.state.error,
            })
            .child(Snackbar { message: ui.notice })
            .child(TypingIndicator {
                users: timeline.state.typing_users,
            })
            .child(composer(
                ui,
                &room_id,
                thread_root.as_deref(),
                &timeline,
                "Message",
            ))
            .maybe_child(viewer)
    }
}

/// Above the app bar, the composer and their menus.
const VIEWER_LAYER: i16 = 2000;

/// The composer, keyed on the edited event so an edit gets a fresh one.
fn composer(
    ui: RoomUiCtx,
    room_id: &str,
    thread_root: Option<&str>,
    timeline: &use_room_timeline::RoomTimeline,
    placeholder: &'static str,
) -> Rect {
    let key = match ui.editing.read().as_ref() {
        Some(editing) => format!("edit-{}", editing.event_id),
        // Per room: a room → room navigation reusing the page gets a fresh
        // composer (its draft, not the previous room's text).
        None => format!("normal-{room_id}-{}", thread_root.unwrap_or_default()),
    };
    rect().key(key).width(Size::fill()).child(ComposeBar {
        room_id: room_id.to_string(),
        thread_root: thread_root.map(str::to_string),
        action_tx: timeline.handle.actions(),
        placeholder,
    })
}

/// "Delete message?" for `ui.confirm_delete`.
fn delete_confirm(
    ui: RoomUiCtx,
    action_tx: std::sync::Arc<tokio::sync::mpsc::UnboundedSender<MsgAction>>,
) -> Option<Element> {
    let event_id = ui.confirm_delete.read().clone()?;
    let mut open = ui.confirm_delete;
    Some(
        confirm_dialog(
            "Delete message?",
            "It will be removed for everyone in the room.",
            "Delete",
            move || open.set(None),
            move || {
                open.set(None);
                let _ = action_tx.send(MsgAction::Delete {
                    event_id: event_id.clone(),
                });
            },
        )
        .into_element(),
    )
}

/// Every emoji, reacting to the message picked in its menu.
fn react_picker(
    ui: RoomUiCtx,
    action_tx: std::sync::Arc<tokio::sync::mpsc::UnboundedSender<MsgAction>>,
) -> Option<Element> {
    let event_id = ui.react_picker.read().clone()?;
    let mut open = ui.react_picker;
    Some(
        crate::ui::components::EmojiPicker {
            title: "React",
            on_pick: EventHandler::new(move |key: String| {
                crate::utils::haptics::play(crate::utils::haptics::Haptic::Click);
                let _ = action_tx.send(MsgAction::React {
                    event_id: event_id.clone(),
                    key,
                });
                open.set(None);
            }),
            on_close: EventHandler::new(move |_| open.set(None)),
        }
        .into_element(),
    )
}
