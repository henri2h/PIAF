//! A thread of a room: its root message, then its replies, and a composer
//! that sends into it. The conversation itself is the room's `RoomView` on a
//! thread-focused timeline.

use std::cell::RefCell;

use freya::prelude::*;

use crate::ui::pages::room::RoomView;

thread_local! {
    /// The thread whose page should open with the composer focused.
    static COMPOSE_ON_OPEN: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Opens the thread of `thread_root` ready to type ("Reply in thread").
pub fn reply_in_thread(room_id: String, thread_root: String) {
    COMPOSE_ON_OPEN.with(|c| *c.borrow_mut() = Some(thread_root.clone()));
    crate::app::navigation::open_thread(room_id, thread_root);
}

/// Whether the page of `thread_root` was opened to type; clears the request.
pub(crate) fn take_compose_request(thread_root: &str) -> bool {
    COMPOSE_ON_OPEN.with(|c| c.borrow_mut().take()).as_deref() == Some(thread_root)
}

#[derive(PartialEq)]
pub struct ThreadPage {
    pub room_id: String,
    pub thread_root: String,
}

impl Component for ThreadPage {
    fn render(&self) -> impl IntoElement {
        // Keyed: thread → thread navigation must not reuse the timeline.
        rect()
            .key(format!("{}|{}", self.room_id, self.thread_root))
            .expanded()
            .child(RoomView {
                room_id: self.room_id.clone(),
                thread_root: Some(self.thread_root.clone()),
            })
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;
    use crate::Route;

    #[test]
    fn thread_route_round_trips() {
        let route = Route::ThreadPage {
            room_id: "!abc:example.org".to_string(),
            thread_root: "$Xy-z_09:example.org".to_string(),
        };
        let parsed = Route::from_str(&route.to_string()).ok();
        assert!(parsed == Some(route));
    }

    #[test]
    fn compose_request_is_taken_once_for_its_thread() {
        COMPOSE_ON_OPEN.with(|c| *c.borrow_mut() = Some("$a".to_string()));
        assert!(!take_compose_request("$b"));
        COMPOSE_ON_OPEN.with(|c| *c.borrow_mut() = Some("$a".to_string()));
        assert!(take_compose_request("$a"));
        assert!(!take_compose_request("$a"));
    }
}
