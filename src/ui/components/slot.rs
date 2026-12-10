use freya::prelude::*;

/// `element`, else an empty placeholder: keeps the position of the siblings
/// after it. Unkeyed siblings pair by position, so an optional child that
/// comes and goes before a stateful one would remount it (images blink,
/// text fields lose their caret). Not for parents with `spacing`.
pub fn slot(element: Option<Element>) -> Element {
    element.unwrap_or_else(|| rect().into_element())
}
