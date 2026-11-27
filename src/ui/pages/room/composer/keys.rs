//! The composer text area's keyboard and pointer handlers.

use std::rc::Rc;

use freya::prelude::*;
use freya::text_edit::*;

use super::super::ui_ctx::{Editing, ReplyTo};
use super::preview::PendingAttachment;
use crate::utils::ime_edit::{Composing, finish_composition};
use crate::utils::members::MemberItem;

pub(super) struct Keys<S: FnMut() + Clone + 'static> {
    pub editable: UseEditable,
    pub touch: TouchEdit,
    pub a11y_id: AccessibilityId,
    pub preedit: Composing,
    pub editing: State<Option<Editing>>,
    pub reply_to: State<Option<ReplyTo>>,
    pub paste_pending: State<Option<PendingAttachment>>,
    pub first_suggestion: Option<MemberItem>,
    pub pick: Rc<dyn Fn(MemberItem)>,
    pub send: S,
}

impl<S: FnMut() + Clone + 'static> Keys<S> {
    pub fn on_key_down(self) -> impl FnMut(Event<KeyboardEventData>) + 'static {
        let Keys {
            editable,
            touch,
            a11y_id,
            preedit,
            mut editing,
            mut reply_to,
            #[allow(unused_variables, unused_mut)]
            mut paste_pending,
            first_suggestion,
            pick,
            mut send,
        } = self;
        move |e: Event<KeyboardEventData>| {
            finish_composition(&preedit);
            // Esc cancels a reply or edit first, then leaves the composer
            // so keyboard navigation works again.
            if e.key == Key::Named(NamedKey::Escape) {
                if editing.peek().is_some() {
                    editing.set(None);
                } else if reply_to.peek().is_some() {
                    reply_to.set(None);
                } else {
                    a11y_id.request_unfocus();
                }
                return;
            }
            touch.show_menu(false);
            // The key only, never the typed text.
            tracing::debug!(
                target: "piaf::composer",
                key = match &e.key {
                    Key::Character(c) => format!("char({} chars)", c.chars().count()),
                    key => format!("{key:?}"),
                },
                "key down",
            );
            let enter = e.key == Key::Named(NamedKey::Enter) && !e.modifiers.shift();
            // Tab or Enter take the first `@` suggestion.
            if let Some(member) = first_suggestion.clone()
                && (enter || e.key == Key::Named(NamedKey::Tab))
            {
                pick(member);
                return;
            }
            // On a touch keyboard Enter starts a new line; the send button sends.
            if enter && !cfg!(target_os = "android") {
                send();
                return;
            }
            // Ctrl+V: an image on the clipboard (or a copied image file) is
            // previewed for sending, instead of pasting its text (a path, a URL).
            #[cfg(not(target_os = "android"))]
            if e.modifiers.ctrl()
                && matches!(&e.key, Key::Character(c) if c.eq_ignore_ascii_case("v"))
                && let Some(image) = crate::utils::clipboard::read_image()
            {
                let (mime, ext) = crate::utils::media::sniff_image_mime(&image);
                paste_pending.set(Some(PendingAttachment::new(
                    crate::utils::media::PickedFile {
                        file_name: format!("paste.{ext}"),
                        mime,
                        bytes: image,
                    },
                )));
                return;
            }
            let mut editable = editable;
            editable.process_event(EditableEvent::KeyDown {
                key: &e.key,
                modifiers: e.modifiers,
                editor_line: None,
                holder: None,
            });
        }
    }
}
