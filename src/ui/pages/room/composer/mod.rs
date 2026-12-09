mod attachments;
pub(crate) mod compose_line;
mod context_card;
mod draft;
mod height;
pub(crate) mod ime;
mod keys;
mod mentions;
mod poll_form;
mod preview;
mod send;
mod shared;
mod voice;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use freya::prelude::*;
use freya::text_edit::*;
use tokio::sync::mpsc::UnboundedSender;

use crate::ui::components::{EmojiPicker, IconButton, slot, use_fade, use_fading};
use crate::utils::drafts;
use crate::utils::haptics::{self, Haptic};
use crate::utils::ime_edit::{Composing, finish_composition};
use crate::utils::media::AttachSource;
use crate::utils::use_app_colors;

use super::MsgAction;
use super::ui_ctx::use_room_ui_ctx;
use attachments::{attach_sheet, pick_into, sending_banner};
use compose_line::ComposeLine;
use context_card::{Context, context_card};
use draft::{use_draft, use_typing_notice};
use height::{ComposerHeight, V_PAD, use_composer_height};
use keys::Keys;
use mentions::{suggestion_list, use_mentions};
use poll_form::PollForm;
use preview::{AttachmentPreview, PendingAttachment};
use send::Sender;
use shared::use_shared_content;
use voice::{RecordingBar, mic_button, use_voice_recorder};

/// The message composer. Reply / edit state comes from the room's
/// `RoomUiCtx`; it is keyed on the edited event, so an edit gets a fresh one.
#[derive(Clone)]
pub struct ComposeBar {
    pub room_id: String,
    /// Sends land in this thread (the timeline is focused on it; attachments
    /// get the relation here).
    pub thread_root: Option<String>,
    pub action_tx: Arc<UnboundedSender<MsgAction>>,
    /// Shown while empty ("Message"; "Write a post" on a profile).
    pub placeholder: &'static str,
}

impl PartialEq for ComposeBar {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.action_tx, &other.action_tx)
            && self.room_id == other.room_id
            && self.thread_root == other.thread_root
            && self.placeholder == other.placeholder
    }
}

/// Replaces the composer's text, the cursor at `cursor` (UTF-16 units).
fn set_text(mut editable: UseEditable, text: String, cursor: usize) {
    *editable.editor_mut().write() = RopeEditor::new(
        text,
        TextSelection::new_cursor(cursor),
        0,
        EditorHistory::new(Duration::from_millis(10)),
    );
}

/// Types `inserted` at the cursor (the desktop emoji button).
fn insert_at_cursor(editable: UseEditable, inserted: &str) {
    let (text, cursor) = {
        let editor = editable.editor().peek();
        let text = editor.rope().to_string();
        let cursor = editor.cursor_pos();
        let head = mentions::utf16_prefix(&text, cursor);
        let tail = &text[head.len()..];
        (
            format!("{head}{inserted}{tail}"),
            cursor + inserted.encode_utf16().count(),
        )
    };
    set_text(editable, text, cursor);
}

impl Component for ComposeBar {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let ui = use_room_ui_ctx();
        let (mut editing, mut reply_to) = (ui.editing, ui.reply_to);
        let action_tx = self.action_tx.clone();
        let poll_tx = self.action_tx.clone();
        let room_id = self.room_id.clone();
        let thread_root = self.thread_root.clone();
        let draft_key = drafts::key(&room_id, thread_root.as_deref());

        let a11y_id = use_a11y();
        let focus = use_focus(a11y_id);
        let touch = use_touch_edit();
        // The soft keyboard's word in progress (Android): a UTF-16 range of the text.
        let preedit: Composing = use_hook(|| Rc::new(RefCell::new(None)));
        let line_heights: State<Vec<f32>> = use_state(Vec::new);
        let scroll = use_scroll_controller(ScrollConfig::default);
        let editable = use_editable(String::new, EditableConfig::new);
        // Picked or pasted file shown before it is sent; a send in progress.
        let pending: State<Option<PendingAttachment>> = use_state(|| None);
        let sending: State<bool> = use_state(|| false);
        let scope = use_hook(current_scope_id);
        let recorder = use_voice_recorder();
        // Android: the attach sheet (gallery, camera, file).
        let mut attach_sheet_open = use_state(|| false);
        // The poll form (from the attach sheet, or its own button on desktop).
        let mut poll_open = use_state(|| false);
        // Desktop: the emoji picker (Android types emojis from its keyboard).
        let mut emoji_open = use_state(|| false);

        let draft_gen = use_draft(editable, &draft_key, editing);
        use_shared_content(&room_id, thread_root.is_some(), editable, pending);

        let is_editing = editing.read().is_some();
        let is_replying = reply_to.read().is_some();
        // Kept while it fades out.
        let context = use_fading(
            if is_editing {
                Some(Context::Editing)
            } else {
                reply_to.read().clone().map(|r| Context::Replying {
                    sender: r.sender,
                    body: r.body,
                })
            },
            150,
        );

        // `i` (keyboard navigation), a reply or an edit focus the composer.
        let compose_focus = *ui.compose_focus.read();
        use_side_effect_with_deps(&compose_focus, move |&requests| {
            if requests > 0 {
                a11y_id.request_focus();
            }
        });
        let focus_trigger = is_replying || is_editing;
        use_side_effect_with_deps(&focus_trigger, move |&active| {
            if active {
                a11y_id.request_focus();
            }
        });
        // Opening the room with Enter from the list focuses the composer.
        let key_nav = crate::app::keys::use_key_nav();
        use_side_effect(move || {
            let Some(nav) = key_nav else { return };
            let mut pending = nav.focus_composer;
            if *pending.read() {
                pending.set(false);
                a11y_id.request_focus();
            }
        });
        // The media viewer covers the composer: let go of the keyboard.
        let viewer_open = ui.image_viewer.read().is_some();
        use_side_effect_with_deps(&viewer_open, move |&open| {
            if open {
                a11y_id.request_unfocus();
            }
        });

        use_typing_notice(editable, action_tx.clone());
        let mentions = use_mentions(editable, &room_id, a11y_id);
        let suggested = mentions.suggested.clone();
        let pick_mention = mentions.pick.clone();
        let do_send = Sender {
            editable,
            preedit: preedit.clone(),
            draft_key: draft_key.clone(),
            draft_gen,
            action_tx,
            editing,
            reply_to,
            mentions: mentions.picked,
            timeline_scroll: ui.scroll,
        }
        .into_handler();
        let on_key_down = Keys {
            editable,
            touch,
            a11y_id,
            preedit: preedit.clone(),
            editing,
            reply_to,
            paste_pending: pending,
            first_suggestion: suggested.first().cloned(),
            pick: pick_mention.clone(),
            send: do_send.clone(),
        }
        .on_key_down();
        let on_key_up = move |e: Event<KeyboardEventData>| {
            let mut editable = editable;
            editable.process_event(EditableEvent::KeyUp { key: &e.key });
        };
        let on_global_pointer_up = move |e: Event<PointerEventData>| {
            let mut editable = editable;
            editable.process_event(EditableEvent::Release);
            if matches!(*e, PointerEventData::Touch(_)) {
                touch.touch_end(editable.editor().peek().has_any_selection());
            }
        };
        let on_cancel = move |_| {
            if editing.peek().is_some() {
                editing.set(None);
            } else {
                reply_to.set(None);
            }
        };
        let on_attach = move |_| {
            if cfg!(target_os = "android") {
                // The keyboard would cover the sheet: the composer lets go of it.
                a11y_id.request_unfocus();
                attach_sheet_open.set(true);
            } else {
                pick_into(AttachSource::File, pending, scope);
            }
        };

        let ComposerHeight {
            line_count,
            inner_h,
            is_empty,
        } = use_composer_height(editable, line_heights, scroll);

        ime::use_composer_ime(editable, focus, preedit.clone());
        let is_focused = focus().is_focused();

        let edit_menu = (is_focused && touch.is_menu_shown()).then(|| {
            let has_selection = editable.editor().read().has_any_selection();
            let preedit = preedit.clone();
            let on_action = move |action: EditAction| {
                finish_composition(&preedit);
                action.apply(editable);
                // Select all keeps the menu up, to copy or cut next.
                touch.show_menu(action == EditAction::SelectAll);
            };
            rect()
                .position(Position::new_absolute().top(-44.).left(48.))
                // Above the timeline rows (layers grow per nesting level).
                .layer(1000)
                .child(EditMenu::new(
                    EditAction::available(has_selection, true),
                    on_action,
                ))
        });

        // Send (or confirm an edit) once there is something to send, else
        // the mic (Android).
        let can_send = !is_empty || is_editing;
        let send_shown = use_fade(can_send, 150);
        let mic_shown = use_fade(cfg!(target_os = "android") && !can_send, 150);
        let hold = *recorder.hold.read();
        let placeholder = if is_editing {
            "Edit message"
        } else if is_replying {
            "Reply"
        } else {
            self.placeholder
        };

        let text_area = rect()
            .a11y_id(a11y_id)
            .a11y_focusable(true)
            .a11y_role(AccessibilityRole::TextInput)
            // Shown by `use_composer_ime` (Android).
            .a11y_app_keyboard()
            .on_key_down(on_key_down)
            .on_key_up(on_key_up)
            .on_global_pointer_up(on_global_pointer_up)
            .on_pointer_down(move |_| {
                // Already focused: no focus change shows the keyboard, but
                // Android may have hidden it (back gesture).
                if focus.peek().is_focused() {
                    crate::utils::ime::reshow();
                }
                a11y_id.request_focus();
            })
            .on_touch_start(move |e: Event<TouchEventData>| {
                touch.touch_start(e.global_location, editable, || {
                    haptics::play(Haptic::HeavyClick)
                })
            })
            .on_touch_move(move |e: Event<TouchEventData>| touch.touch_move(e.global_location))
            .width(Size::flex(1.0))
            .height(Size::px(inner_h + V_PAD * 2.))
            .overflow(Overflow::Clip)
            .child(
                ScrollView::new_controlled(scroll)
                    .width(Size::fill())
                    .height(Size::fill())
                    .child(
                        rect()
                            .vertical()
                            .width(Size::fill())
                            .padding(Gaps::new(V_PAD, 4., V_PAD, 0.))
                            // Over the empty first line: still shown while
                            // focused, the cursor at its start.
                            .maybe_child(is_empty.then(|| {
                                label()
                                    .position(Position::new_absolute().top(0.).left(0.))
                                    .text(placeholder)
                                    .font_size(16.)
                                    .color(c.on_surface_muted)
                            }))
                            .children((0..line_count).map(|i| {
                                ComposeLine {
                                    line_index: i,
                                    editable,
                                    c,
                                    is_focused,
                                    touch,
                                    heights: line_heights,
                                    font_size: 16.,
                                    bold: false,
                                    remote: Vec::new(),
                                    markdown: None,
                                    on_check: None,
                                }
                                .into_element()
                            })),
                    ),
            );

        let mut on_submit = do_send;
        rect()
            .vertical()
            .width(Size::fill())
            .background(c.surface)
            // Slots and keys: what comes and goes must not remount the text field.
            .child(slot(attach_sheet_open().then(|| {
                attach_sheet(attach_sheet_open, pending, poll_open, scope, c)
            })))
            .child(slot(poll_open().then(|| {
                PollForm {
                    open: poll_open,
                    action_tx: poll_tx.clone(),
                    timeline_scroll: ui.scroll,
                }
                .into_element()
            })))
            .child(slot(emoji_open().then(|| {
                EmojiPicker {
                    title: "Emoji",
                    on_pick: EventHandler::new(move |emoji: String| {
                        insert_at_cursor(editable, &emoji);
                        emoji_open.set(false);
                        a11y_id.request_focus();
                    }),
                    on_close: EventHandler::new(move |_| emoji_open.set(false)),
                }
                .into_element()
            })))
            .child(slot(pending.read().is_some().then(|| {
                AttachmentPreview {
                    room_id: room_id.clone(),
                    thread_root: thread_root.clone(),
                    pending,
                    sending,
                    scope,
                    timeline_scroll: ui.scroll,
                }
                .into_element()
            })))
            .child(slot(sending_banner(*sending.read(), c)))
            // ── Input row: the pill (suggestions, card, attach, text) and send ─
            .child(
                rect()
                    .maybe_child(edit_menu)
                    .horizontal()
                    .content(Content::Flex)
                    .width(Size::fill())
                    .padding(Gaps::new(6., 8., 8., 8.))
                    // Multi-line text grows upwards; the buttons stay at the bottom.
                    .cross_align(Alignment::End)
                    .spacing(6.)
                    .child(
                        rect()
                            .key("pill")
                            .vertical()
                            .width(Size::flex(1.))
                            .corner_radius(24.)
                            .overflow(Overflow::Clip)
                            .background(c.surface_container)
                            .child(slot((!suggested.is_empty()).then(|| {
                                suggestion_list(suggested, &room_id, move |m| pick_mention(m), c)
                            })))
                            .child(slot(context.map(|(context, opacity)| {
                                context_card(context, opacity, on_cancel, c)
                            })))
                            .child(
                                rect()
                                    .horizontal()
                                    .width(Size::fill())
                                    .content(Content::Flex)
                                    .cross_align(Alignment::End)
                                    .child(
                                        IconButton::new(
                                            freya_icons::lucide::paperclip(),
                                            c.on_surface_variant,
                                            on_attach,
                                        )
                                        .tooltip("Attach")
                                        .size(48., 22.),
                                    )
                                    // Desktop: attach opens the file dialog, so
                                    // polls get their own button.
                                    .maybe_child((!cfg!(target_os = "android")).then(|| {
                                        IconButton::new(
                                            freya_icons::lucide::chart_bar(),
                                            c.on_surface_variant,
                                            move |_| poll_open.set(true),
                                        )
                                        .tooltip("Create a poll")
                                        .size(40., 20.)
                                    }))
                                    .maybe_child((!cfg!(target_os = "android")).then(|| {
                                        IconButton::new(
                                            freya_icons::lucide::smile(),
                                            c.on_surface_variant,
                                            move |_| emoji_open.set(true),
                                        )
                                        .tooltip("Emoji")
                                        .size(40., 20.)
                                    }))
                                    .child(text_area)
                                    .maybe_child(hold.map(|hold| RecordingBar { hold, c })),
                            ),
                    )
                    .maybe_child((send_shown > 0.).then(|| {
                        rect()
                            .key("send")
                            .opacity(send_shown)
                            .scale((0.6 + 0.4 * send_shown, 0.6 + 0.4 * send_shown))
                            .child(
                                IconButton::new(
                                    if is_editing {
                                        freya_icons::lucide::check()
                                    } else {
                                        freya_icons::lucide::send_horizontal()
                                    },
                                    c.on_primary,
                                    move |_| on_submit(),
                                )
                                .background(c.primary)
                                .tooltip(if is_editing { "Save" } else { "Send" })
                                .size(48., 22.),
                            )
                    }))
                    .maybe_child((send_shown == 0. && mic_shown > 0.).then(|| {
                        let target = (room_id.clone(), thread_root.clone());
                        mic_button(recorder, target, mic_shown, c)
                    })),
            )
    }
}
