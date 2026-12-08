use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use freya::prelude::*;
use matrix_sdk_ui::timeline::TimelineItem;
use tokio::sync::mpsc::UnboundedSender;

use crate::ui::components::{
    IconButton, TopAppBar, TopAppBarAction, TopAppBarTitle, confirm_dialog,
};
use crate::utils::const_values::AppColors;
use crate::utils::insets::status_bar_inset;
use crate::utils::matrix::my_user_id;
use crate::utils::use_app_colors;
use crate::{Route, WIDE_MODE};

use super::MsgAction;
use super::message_ops::{self, Picked};
use super::ui_ctx::{RoomUiCtx, use_room_ui_ctx};

const BAR_HEIGHT: f32 = 64.;

/// Room title, with an info action when `with_actions` (search is in the
/// room's info); back button in narrow mode only.
pub(super) fn room_app_bar(
    room_id: &str,
    name: &str,
    subtitle: Option<String>,
    with_actions: bool,
) -> TopAppBar {
    let on_back: Option<Rc<dyn Fn()>> = if WIDE_MODE.load(Ordering::Relaxed) {
        None
    } else {
        Some(Rc::new(crate::app::navigation::go_back_or_home))
    };
    let push = |route: Route| -> Rc<dyn Fn()> {
        Rc::new(move || crate::app::navigation::push(route.clone()))
    };
    TopAppBar {
        title: TopAppBarTitle::Room {
            color: crate::utils::id_color(room_id),
            room_id: room_id.to_string(),
            name: name.to_string(),
            subtitle,
            // Like other messaging apps: the title opens the room's info.
            on_press: with_actions.then(|| {
                push(Route::RoomSettings {
                    room_id: room_id.to_string(),
                })
            }),
        },
        on_back,
        actions: if !with_actions {
            vec![]
        } else {
            vec![TopAppBarAction::IconButton {
                icon: freya_icons::lucide::info(),
                on_press: push(Route::RoomSettings {
                    room_id: room_id.to_string(),
                }),
            }]
        },
    }
}

/// The line under the room's name: who is typing, else the member count in
/// groups (nothing in DMs).
pub(super) fn subtitle(is_dm: bool, typing: &[String], members: u64) -> Option<String> {
    if is_dm {
        return (!typing.is_empty()).then(|| "typing…".to_string());
    }
    Some(match typing {
        [] if members == 0 => return None,
        [] if members == 1 => "1 member".to_string(),
        [] => format!("{members} members"),
        [one] => format!("{one} is typing…"),
        [a, b] => format!("{a}, {b} are typing…"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more are typing…", rest.len()),
    })
}

/// The joined room's bar: its title and who is typing, or the selection
/// bar while messages are selected.
pub(super) struct RoomAppBar {
    pub room_id: String,
    /// A thread's page: "Thread" and a back button.
    pub thread: bool,
    pub name: String,
    pub is_dm: State<bool>,
    pub typing: State<Vec<String>>,
    /// Peeked by the selection's actions only (no re-render per update).
    pub messages: State<Vec<Arc<TimelineItem>>>,
    pub action_tx: Arc<UnboundedSender<MsgAction>>,
}

impl PartialEq for RoomAppBar {
    fn eq(&self, other: &Self) -> bool {
        self.room_id == other.room_id
            && self.thread == other.thread
            && self.name == other.name
            && self.is_dm == other.is_dm
            && self.typing == other.typing
            && self.messages == other.messages
            && Arc::ptr_eq(&self.action_tx, &other.action_tx)
    }
}

impl Component for RoomAppBar {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let ui = use_room_ui_ctx();
        let confirm = use_state(|| false);
        let selection = ui.selection.read().clone();
        match selection {
            Some(ids) => self.selection_bar(ui, ids, confirm, c).into_element(),
            None if self.thread => TopAppBar::new("Thread").into_element(),
            None => {
                let members = crate::utils::matrix::get_room(&self.room_id)
                    .map_or(0, |room| room.joined_members_count());
                let subtitle = subtitle(*self.is_dm.read(), &self.typing.read(), members);
                room_app_bar(&self.room_id, &self.name, subtitle, true).into_element()
            }
        }
    }
}

impl RoomAppBar {
    fn selection_bar(
        &self,
        ui: RoomUiCtx,
        ids: Vec<String>,
        confirm: State<bool>,
        c: AppColors,
    ) -> Rect {
        let messages = self.messages;
        let picked =
            move |ids: &[String]| -> Vec<Picked> { message_ops::picked(&messages.peek(), ids) };
        let mut selection = ui.selection;
        let me = my_user_id();
        let items = picked(&ids);
        let can_delete = !items.is_empty()
            && (ui.rights.read().can_redact_others
                || items.iter().all(|p| Some(&p.sender_id) == me.as_ref()));

        let button = |icon: Bytes, tooltip: &'static str, mut on_press: Box<dyn FnMut()>| {
            IconButton::new(icon, c.on_surface_variant, move |_| on_press())
                .size(48., 24.)
                .tooltip(tooltip)
                .into_element()
        };
        let mut actions: Vec<Element> = vec![];
        {
            let ids = ids.clone();
            let mut notice = ui.notice;
            actions.push(button(
                freya_icons::lucide::copy(),
                "Copy",
                Box::new(move || {
                    Clipboard::set_text_deferred(message_ops::items_text(&picked(&ids)));
                    notice.set(Some("Copied".to_string()));
                    selection.set(None);
                }),
            ));
        }
        #[cfg(target_os = "android")]
        {
            let ids = ids.clone();
            actions.push(button(
                freya_icons::lucide::share_2(),
                "Share",
                Box::new(move || {
                    message_ops::share(picked(&ids), ui.scope);
                    selection.set(None);
                }),
            ));
        }
        {
            let ids = ids.clone();
            let mut forward = ui.forward;
            actions.push(button(
                freya_icons::lucide::forward(),
                "Forward",
                Box::new(move || {
                    let msgtypes: Vec<_> = picked(&ids).into_iter().map(|p| p.msgtype).collect();
                    if !msgtypes.is_empty() {
                        forward.set(Some(msgtypes));
                    }
                    selection.set(None);
                }),
            ));
        }
        if can_delete {
            let mut confirm = confirm;
            actions.push(button(
                freya_icons::lucide::trash_2(),
                "Delete",
                Box::new(move || confirm.set(true)),
            ));
        }

        let dialog = confirm.read().then(|| {
            let mut confirm = confirm;
            let tx = self.action_tx.clone();
            let count = items.len();
            let ids: Vec<String> = ids.clone();
            confirm_dialog(
                if count == 1 {
                    "Delete message?".to_string()
                } else {
                    format!("Delete {count} messages?")
                },
                "They will be removed for everyone in the room.",
                "Delete",
                move || confirm.set(false),
                move || {
                    confirm.set(false);
                    for event_id in &ids {
                        let _ = tx.send(MsgAction::Delete {
                            event_id: event_id.clone(),
                        });
                    }
                    selection.set(None);
                },
            )
        });

        rect()
            .vertical()
            .width(Size::fill())
            .background(c.surface_container)
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::px(status_bar_inset())),
            )
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .content(Content::Flex)
                    .height(Size::px(BAR_HEIGHT))
                    .cross_align(Alignment::Center)
                    .padding(Gaps::new(0., 4., 0., 0.))
                    .spacing(4.)
                    .child(
                        IconButton::new(
                            freya_icons::lucide::x(),
                            c.on_surface_variant,
                            move |_| selection.set(None),
                        )
                        .size(48., 24.),
                    )
                    .child(
                        label()
                            .width(Size::flex(1.))
                            .text(format!("{} selected", ids.len()))
                            .max_lines(1)
                            .font_size(18.)
                            .font_weight(FontWeight::MEDIUM)
                            .color(c.on_surface),
                    )
                    .children(actions),
            )
            .maybe_child(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::subtitle;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn dm_shows_typing_only() {
        assert_eq!(subtitle(true, &[], 2), None);
        assert_eq!(
            subtitle(true, &names(&["Ann"]), 2).as_deref(),
            Some("typing…")
        );
    }

    #[test]
    fn group_shows_members_or_typing() {
        assert_eq!(subtitle(false, &[], 12).as_deref(), Some("12 members"));
        assert_eq!(subtitle(false, &[], 1).as_deref(), Some("1 member"));
        assert_eq!(subtitle(false, &[], 0), None);
        assert_eq!(
            subtitle(false, &names(&["Ann"]), 12).as_deref(),
            Some("Ann is typing…")
        );
        assert_eq!(
            subtitle(false, &names(&["Ann", "Bob"]), 12).as_deref(),
            Some("Ann, Bob are typing…")
        );
        assert_eq!(
            subtitle(false, &names(&["Ann", "Bob", "Cy", "Di"]), 12).as_deref(),
            Some("Ann, Bob and 2 more are typing…")
        );
    }
}
