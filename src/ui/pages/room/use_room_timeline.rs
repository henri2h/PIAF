use std::collections::HashMap;
use std::sync::Arc;

use freya::prelude::*;
use matrix_sdk_ui::timeline::{EmbeddedEvent, TimelineItem, VirtualTimelineItem};

use super::message_row::shows_row;
use super::focus::row_key;
use super::timeline_task::{TimelineEvents, TimelineHandle, TimelineMode, spawn_timeline};
use super::timeline_view::scroll_anchor::left_at;

/// A row to scroll to once it is measured, loading history until it is found.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct PendingFocus {
    /// Its row key (an event id, or a virtual item's key).
    pub key: String,
    /// Pages of history still allowed to look for it; `None`: up to the
    /// room's start.
    pub pages_left: Option<u8>,
    /// Space kept between the view's top and the row's top (negative: that
    /// much of the row hidden above).
    pub margin: f32,
    /// A message the user asked to see: eased to and highlighted.
    pub flash: bool,
}

/// Space kept above a message or the read marker scrolled to.
pub(super) const FOCUS_MARGIN: f32 = 80.;

impl PendingFocus {
    /// A message the user asked for (a reply, a search result).
    pub fn event(event_id: String) -> Self {
        Self {
            key: event_id,
            pages_left: None,
            margin: FOCUS_MARGIN,
            flash: true,
        }
    }
}

/// Pages loaded on opening to find the read marker when the first page
/// doesn't hold it (a room with many unread messages).
const READ_MARKER_PAGES: u8 = 3;
/// Pages loaded to get back where a room was left: the user may have
/// scrolled far up (the pages come from the local event cache).
const LEFT_AT_PAGES: u8 = 30;

/// Reactive timeline state, owned by the component that called `use_room_timeline`.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct TimelineState {
    pub messages: State<Vec<Arc<TimelineItem>>>,
    pub room_name: State<String>,
    pub is_dm: State<bool>,
    pub loading: State<bool>,
    pub paginating: State<bool>,
    pub at_start: State<bool>,
    /// Keep paginating while content is shorter than the viewport.
    pub auto_fill: State<bool>,
    pub typing_users: State<Vec<String>>,
    /// Row to scroll to once rows are measured (history loads until it is found).
    pub pending_focus: State<Option<PendingFocus>>,
    /// The last action that failed, for the snackbar.
    pub error: State<Option<String>>,
    /// Latest replies fetched for thread summaries the SDK left without one,
    /// by root event id.
    pub thread_latest: State<HashMap<String, Arc<EmbeddedEvent>>>,
}

#[derive(Clone, PartialEq)]
pub(super) struct RoomTimeline {
    pub handle: TimelineHandle,
    pub state: TimelineState,
    /// Follows the latest messages (the room's, or a thread's); not a
    /// timeline around a searched event.
    pub live: bool,
    /// Set on a thread's timeline.
    pub thread_root: Option<String>,
}

impl RoomTimeline {
    /// Starts a page load unless one is running or history is exhausted.
    pub fn request_page(&self) {
        let mut paginating = self.state.paginating;
        if !*paginating.peek() && !*self.state.at_start.peek() {
            // Only a page that was asked for is waited for: after the task
            // ended (room missing, build failed) nothing would end it.
            if self.handle.paginate() {
                paginating.set(true);
            }
        }
    }
}

pub(super) fn use_room_timeline(room_id: &str, mode: TimelineMode) -> RoomTimeline {
    let live = !matches!(mode, TimelineMode::Event(_));
    let thread_root = mode.thread_root().map(str::to_string);
    let state = TimelineState {
        messages: use_state(Vec::new),
        room_name: use_state(|| room_id.to_string()),
        is_dm: use_state(|| false),
        loading: use_state(|| true),
        paginating: use_state(|| false),
        at_start: use_state(|| false),
        auto_fill: use_state(|| false),
        typing_users: use_state(Vec::new),
        pending_focus: use_state(|| None),
        error: use_state(|| None),
        thread_latest: use_state(HashMap::new),
    };

    // The receive loop must not hold the handle: dropping it is what stops the task.
    let handle = use_hook(|| {
        let (handle, events) = spawn_timeline(room_id.to_string(), mode.clone());
        spawn(receive(state, events, room_id.to_string(), mode));
        handle
    });

    RoomTimeline {
        handle,
        state,
        live,
        thread_root,
    }
}

/// Smol side: mirrors timeline task output into the states.
async fn receive(
    mut st: TimelineState,
    mut events: TimelineEvents,
    room_id: String,
    mode: TimelineMode,
) {
    let mut marker = MarkerPin::default();
    if let Ok(init) = events.init.await {
        st.room_name.set(init.name);
        st.is_dm.set(init.is_dm);
        // A searched event, else where the room was left during this run
        // of the app, else the read marker: the first unread message under
        // the app bar.
        // A thread opens at its end.
        let focus = match mode {
            TimelineMode::Event(event_id) => Some(PendingFocus::event(event_id)),
            TimelineMode::Thread(_) => None,
            TimelineMode::Live => left_at(&room_id)
                .map(|anchor| PendingFocus {
                    key: anchor.key,
                    pages_left: Some(LEFT_AT_PAGES),
                    margin: -anchor.hidden,
                    flash: false,
                })
                .or_else(|| read_marker_focus(&init.items, init.has_unread)),
        };
        let searching = is_marker_search(focus.as_ref());
        st.pending_focus.set(focus);
        st.messages.set(marker.apply(init.items, searching));
    }
    st.loading.set(false);
    st.auto_fill.set(true);

    loop {
        tokio::select! {
            done = events.page_done.recv() => {
                let Some(hit_start) = done else { break; };
                st.paginating.set(false);
                let budget = st.pending_focus.peek().as_ref().and_then(|f| f.pages_left);
                if let Some(left) = budget
                    && let Some(focus) = st.pending_focus.write().as_mut()
                {
                    focus.pages_left = Some(left.saturating_sub(1));
                }
                if hit_start {
                    st.at_start.set(true);
                    st.auto_fill.set(false);
                }
            }
            update = events.updates.recv() => {
                let Some(msgs) = update else { break; };
                let searching = is_marker_search(st.pending_focus.peek().as_ref());
                let msgs = marker.apply(msgs, searching);
                let shrunk = msgs.len() < st.messages.peek().len();
                st.messages.set(msgs);
                // `paginating` ends with the page's own message, not with an
                // update (a sync's can arrive while the page is in flight).
                // Same-length updates (receipts, reactions) don't stop the fill.
                if shrunk {
                    // A gappy sync makes the SDK unload all but the newest
                    // messages: load history again until the screen is full.
                    st.at_start.set(false);
                    st.auto_fill.set(true);
                }
            }
            typing = events.typing.recv() => {
                let Some(users) = typing else { break; };
                st.typing_users.set(users);
            }
            error = events.errors.recv() => {
                let Some(error) = error else { break; };
                st.error.set(Some(error.to_string()));
            }
            latest = events.thread_latest.recv() => {
                let Some((root, reply)) = latest else { break; };
                st.thread_latest.write().insert(root, Arc::new(reply));
            }
        }
    }
    // The task ended: no page is coming.
    st.paginating.set(false);
}

fn is_marker_search(focus: Option<&PendingFocus>) -> bool {
    focus.is_some_and(|f| f.key == READ_MARKER_KEY)
}

/// Keeps the "New messages" line where it was when the room opened. The SDK
/// moves its marker with the fully-read marker: each message arriving while
/// the room is read would show it above that message until the receipt
/// moves it to the end again (a row appearing and vanishing).
#[derive(Default)]
struct MarkerPin {
    decided: bool,
    /// The row key of the item before the line (`None`: first row) and the
    /// SDK's marker item, reused so its row key stays the same.
    pin: Option<(Option<String>, Arc<TimelineItem>)>,
}

impl MarkerPin {
    /// `searching`: the marker is still being looked for in older pages.
    fn apply(
        &mut self,
        mut items: Vec<Arc<TimelineItem>>,
        searching: bool,
    ) -> Vec<Arc<TimelineItem>> {
        let is_marker = |item: &Arc<TimelineItem>| {
            matches!(item.as_virtual(), Some(VirtualTimelineItem::ReadMarker))
        };
        if !self.decided {
            match items.iter().position(is_marker) {
                // After the last shown row: nothing is new.
                Some(idx) if items[idx + 1..].iter().any(|i| shows_row(i)) => {
                    let after = idx.checked_sub(1).map(|prev| row_key(&items[prev]));
                    self.pin = Some((after, items[idx].clone()));
                    self.decided = true;
                }
                _ => self.decided = !searching,
            }
            if !self.decided {
                return items;
            }
        }
        items.retain(|item| !is_marker(item));
        if let Some((after, item)) = &self.pin {
            let at = match after {
                None => Some(0),
                Some(key) => items.iter().position(|i| &row_key(i) == key).map(|i| i + 1),
            };
            if let Some(at) = at {
                items.insert(at, item.clone());
            }
        }
        items
    }
}

/// Where to open a live timeline: its read marker when it has one above the
/// end; when the first items hold none but the room has unread messages, the
/// marker is further back: look for it over a few pages.
fn read_marker_focus(items: &[Arc<TimelineItem>], has_unread: bool) -> Option<PendingFocus> {
    let marker = items
        .iter()
        .position(|item| matches!(item.as_virtual(), Some(VirtualTimelineItem::ReadMarker)));
    // Only events no row shows after it: nothing new to open at.
    if marker.is_some_and(|idx| !items[idx + 1..].iter().any(|i| shows_row(i))) {
        return None;
    }
    match open_at(marker, items.len(), has_unread) {
        OpenAt::Marker(idx) => Some(PendingFocus {
            key: row_key(&items[idx]),
            pages_left: None,
            margin: FOCUS_MARGIN,
            flash: false,
        }),
        OpenAt::MarkerToLoad => Some(PendingFocus {
            key: READ_MARKER_KEY.to_string(),
            pages_left: Some(READ_MARKER_PAGES),
            margin: FOCUS_MARGIN,
            flash: false,
        }),
        OpenAt::End => None,
    }
}

#[derive(Debug, PartialEq)]
enum OpenAt {
    /// The read marker, at this index.
    Marker(usize),
    /// The read marker, in pages not loaded yet.
    MarkerToLoad,
    End,
}

/// `marker`: the read marker's index among `len` items.
fn open_at(marker: Option<usize>, len: usize, has_unread: bool) -> OpenAt {
    match marker {
        // A marker after the last message: everything is read.
        Some(idx) if idx + 1 >= len => OpenAt::End,
        Some(idx) => OpenAt::Marker(idx),
        None if has_unread => OpenAt::MarkerToLoad,
        None => OpenAt::End,
    }
}

/// Focus key standing for the read marker, wherever it lands once loaded.
pub(super) const READ_MARKER_KEY: &str = "read-marker";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_at_the_read_marker_only_when_messages_follow_it() {
        assert_eq!(open_at(Some(1), 2, true), OpenAt::End);
        assert_eq!(open_at(Some(0), 2, false), OpenAt::Marker(0));
        // No marker loaded, unread messages: look for it, but not forever.
        assert_eq!(open_at(None, 1, true), OpenAt::MarkerToLoad);
        assert_eq!(open_at(None, 1, false), OpenAt::End);
    }
}
