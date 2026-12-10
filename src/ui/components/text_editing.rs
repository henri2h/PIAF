//! Event plumbing shared by the text fields built on `UseEditable` (the chat
//! composer, the note editor, `SearchField`).

use freya::prelude::*;
use freya::text_edit::*;

use crate::utils::ime_edit::{Composing, finish_composition};

/// `on_key_up`: the editor tracks held keys (shift selection).
pub fn on_key_up(editable: UseEditable) -> impl FnMut(Event<KeyboardEventData>) + Clone {
    move |e: Event<KeyboardEventData>| {
        let mut editable = editable;
        editable.process_event(EditableEvent::KeyUp { key: &e.key });
    }
}

/// `on_global_pointer_up`: ends a mouse selection, and a touch's long press
/// or selection drag (which shows the edit menu).
pub fn on_pointer_up(
    editable: UseEditable,
    touch: TouchEdit,
) -> impl FnMut(Event<PointerEventData>) + Clone {
    move |e: Event<PointerEventData>| {
        let mut editable = editable;
        editable.process_event(EditableEvent::Release);
        if matches!(*e, PointerEventData::Touch(_)) {
            touch.touch_end(editable.editor().peek().has_any_selection());
        }
    }
}

/// Touch editing's Cut / Copy / Paste / Select all bar, while `focused` and
/// the touch asked for it; the caller positions it. `after` runs after each
/// action (e.g. re-syncing the keyboard's copy of the text). `secret`: no
/// copy or cut.
pub fn edit_menu(
    editable: UseEditable,
    touch: TouchEdit,
    composing: &Composing,
    focused: bool,
    secret: bool,
    after: impl Fn() + 'static,
) -> Option<EditMenu> {
    if !(focused && touch.is_menu_shown()) {
        return None;
    }
    let has_selection = editable.editor().read().has_any_selection();
    let composing = composing.clone();
    let on_action = move |action: EditAction| {
        finish_composition(&composing);
        action.apply(editable);
        after();
        // Select all keeps the menu up, to copy or cut next.
        touch.show_menu(action == EditAction::SelectAll);
    };
    Some(EditMenu::new(
        EditAction::available(has_selection, !secret),
        on_action,
    ))
}
