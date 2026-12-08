use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use freya::prelude::*;
use matrix_sdk_ui::timeline::{
    MsgLikeKind, TimelineItem, TimelineItemContent, VirtualTimelineItem,
};

mod date_pill;
mod return_button;
pub(super) mod scroll_anchor;

use date_pill::DatePill;
use return_button::ReturnButton;
use scroll_anchor::row_top_from_end;

pub(super) use super::focus::row_key;
use super::focus::{is_row_key, watch_focus_events};
use super::jump_to_latest::{JumpToLatest, distance_to_end};
use super::message_row::{GroupPosition, MessageRow};
use super::timeline_header::TimelineHeader;
use super::timeline_row::TimelineRow;
use super::use_room_timeline::{PendingFocus, READ_MARKER_KEY, RoomTimeline};
use crate::app::keys::{Area, KeyCommand, use_key_commands};
use crate::logging::RenderTimer;
use crate::utils::matrix::my_user_id;
use crate::utils::{format_date_key, format_date_label};

/// Load older messages once scrolled within this distance of the top.
const LOAD_MORE_THRESHOLD_PX: f64 = 400.;
/// Within this distance of the end, the latest message counts as seen.
pub(super) const AT_END_PX: f32 = 32.;
/// A message scrolled to (search, reply) is highlighted this long.
const FLASH: Duration = Duration::from_millis(1500);
/// Floating things over the timeline: above everything inside the rows
/// (layers add up with nesting).
const FLOATING_LAYER: i16 = 1000;

/// Scrollable message list. Anchored to the bottom: backfilled history lands
/// above without moving what's on screen, and short rooms rest on the composer.
/// `scroll_controller` is owned by `RoomPage` so the position survives the
/// media viewer unmounting this view.
#[derive(PartialEq)]
pub(super) struct TimelineView {
    pub room_id: String,
    pub timeline: RoomTimeline,
    pub scroll_controller: ScrollController,
}

impl Component for TimelineView {
    fn render(&self) -> impl IntoElement {
        let _timer = RenderTimer::new("TimelineView");
        let tl = self.timeline.clone();
        let st = tl.state;
        let scroll_controller = self.scroll_controller;

        let mut content_height = use_state(|| 0.0f32);
        let mut viewport_height = use_state(|| 0.0f32);
        use_room_keys(
            scroll_controller,
            content_height,
            viewport_height,
            super::ui_ctx::use_room_ui_ctx().compose_focus,
        );
        let heights: State<HashMap<String, f32>> = use_state(HashMap::new);
        // Row briefly highlighted after scrolling to it.
        let flash: State<Option<String>> = use_state(|| None);
        // Where the user was before jumping to a message.
        let mut return_to: State<Option<f32>> = use_state(|| None);
        // The last row of the previous render: rows after it are new.
        let last_key = use_hook(|| Rc::new(RefCell::new(None::<String>)));
        let memo = use_hook(|| Rc::new(RefCell::new(ArcMemo::default())));

        // A message to show (a tapped reply, a search result in this room):
        // scrolled to now, or once history loaded up to it.
        {
            let tl = tl.clone();
            use_hook(|| {
                watch_focus_events(self.room_id.clone(), move |eid| {
                    let from = scroll_controller.distance_from_end() as f32;
                    if from >= AT_END_PX {
                        return_to.set(Some(from));
                    }
                    let mut pending_focus = st.pending_focus;
                    pending_focus.set(Some(PendingFocus::event(eid)));
                    scroll_to_pending_focus(
                        &tl,
                        heights,
                        flash,
                        scroll_controller,
                        viewport_height,
                    );
                });
            });
        }

        // At the latest message, on screen: read receipt (not for a timeline
        // around a searched event, which isn't the room's end, nor before the
        // view reached the read marker it opens at: the receipt would move it).
        {
            let tl = tl.clone();
            let marked = use_hook(|| Rc::new(Cell::new((0usize, 0u64))));
            use_side_effect(move || {
                let (len, stamp) = {
                    let messages = st.messages.read();
                    (messages.len(), read_stamp(&messages))
                };
                let distance = distance_to_end(
                    scroll_controller,
                    *content_height.read(),
                    *viewport_height.read(),
                );
                let visible = crate::APP_FOCUSED.load(Ordering::Relaxed);
                let focusing = st.pending_focus.read().is_some();
                if tl.live
                    && visible
                    && !focusing
                    && len > 0
                    && distance < AT_END_PX
                    && marked.get() != (len, stamp)
                {
                    marked.set((len, stamp));
                    tl.handle.mark_read();
                }
            });
        }

        // A row to show: once the rows from it to the end are measured, i.e.
        // after the layout that placed them.
        {
            let tl = tl.clone();
            use_side_effect(move || {
                let _ = (
                    heights.read(),
                    viewport_height.read(),
                    st.pending_focus.read(),
                );
                scroll_to_pending_focus(&tl, heights, flash, scroll_controller, viewport_height);
            });
        }

        // Driven by scroll position so wheel, touch, scrollbar and keys all paginate.
        {
            let tl = tl.clone();
            use_side_effect(move || {
                let (_, y) = Into::<(f64, f64)>::into(scroll_controller);
                if y <= LOAD_MORE_THRESHOLD_PX {
                    tl.request_page();
                }
            });
        }

        // Content shorter than the viewport can't scroll, so fetch until it fills.
        let auto_fill = {
            let tl = tl.clone();
            move || {
                let (vp, content) = (*viewport_height.peek(), *content_height.peek());
                if *st.auto_fill.peek() && vp > 0.0 && content > 0.0 && content < vp {
                    tl.request_page();
                }
            }
        };

        // A page that adds nothing visible changes neither the content nor the
        // viewport: the fill continues when the page ends.
        {
            let auto_fill = auto_fill.clone();
            use_side_effect(move || {
                if !*st.paginating.read() {
                    auto_fill();
                }
            });
        }

        if *st.loading.read() {
            return rect()
                .width(Size::fill())
                .height(Size::flex(1.0))
                .center()
                .child(CircularLoader::new())
                .into_element();
        }

        let auto_fill_on_content = auto_fill.clone();

        let flashed = flash.read().clone();
        let msgs = shown_items(&st.messages.read()).to_vec();
        // Rows after the previous last one arrived at the end: while scrolled
        // up they must not push what is on screen up (see `TimelineRow::follow`).
        let previous_last = last_key.replace(msgs.last().map(|item| row_key(item)));
        let first_new = previous_last
            .and_then(|key| msgs.iter().rposition(|item| is_row_key(item, &key)))
            .map_or(usize::MAX, |idx| idx + 1);
        let is_dm = *st.is_dm.read();
        let my_uid = my_user_id();
        let action_tx = tl.handle.actions();
        let infos = memo.borrow_mut().map(&msgs, row_info);
        let date_labels = day_labels(&infos.iter().map(|i| i.day.clone()).collect::<Vec<_>>());
        let groups = group_positions(
            &infos.iter().map(|i| i.group.clone()).collect::<Vec<_>>(),
            &date_labels.iter().map(Option::is_some).collect::<Vec<_>>(),
        );
        let rows = msgs
            .into_iter()
            .zip(infos)
            .zip(date_labels.into_iter().zip(groups))
            .enumerate()
            .map(|(idx, ((item, info), (date_label, group)))| {
                rect()
                    .key(info.key.clone())
                    .width(Size::fill())
                    .child(TimelineRow {
                        highlighted: flashed.as_ref() == Some(&info.key),
                        row_key: info.key,
                        heights,
                        follow: (idx >= first_new && tl.live).then_some(scroll_controller),
                        row: MessageRow {
                            room_id: self.room_id.clone(),
                            item,
                            date_label,
                            group,
                            my_user_id: my_uid.clone(),
                            action_tx: action_tx.clone(),
                            is_dm,
                        },
                    })
                    .into_element()
            });

        let tl_live = tl.live;
        let content = rect()
            .vertical()
            .width(Size::fill())
            .padding(Gaps::new(4., 0., 4., 0.))
            .child(TimelineHeader {
                room_id: self.room_id.clone(),
                state: st,
                thread: tl.thread_root.is_some(),
            })
            .on_sized(move |e: Event<SizedEventData>| {
                let new_h = e.inner_sizes.height;
                // Any change, not just growth: a prepend can shrink the first row.
                let old_h = *content_height.peek();
                if (new_h - old_h).abs() > 0.5 {
                    // At the end before the change: stay there. Freya's bottom
                    // anchor can keep a stale offset when the content grows then
                    // shrinks in consecutive frames (a page loaded above), leaving
                    // the last message under the composer.
                    let at_end = distance_to_end(scroll_controller, old_h, *viewport_height.peek())
                        < AT_END_PX;
                    // Not for a timeline around an event (search, reply), nor before
                    // the first measure.
                    if at_end
                        && tl_live
                        && old_h > 0.
                        && !scroll_controller.is_dragging()
                        && !scroll_controller.is_animating()
                    {
                        let mut scroll = scroll_controller;
                        scroll.scroll_to(ScrollPosition::End, Direction::Vertical);
                    }
                    content_height.set(new_h);
                }
                auto_fill_on_content();
            })
            .children(rows);

        rect()
            .width(Size::fill())
            .height(Size::flex(1.0))
            .on_sized(move |e: Event<SizedEventData>| {
                let vp_h = e.area.height();
                if (*viewport_height.peek() - vp_h).abs() > 0.5 {
                    viewport_height.set(vp_h);
                }
                auto_fill();
            })
            .child(
                ScrollView::new_controlled(scroll_controller)
                    .width(Size::fill())
                    .height(Size::fill())
                    .child(content),
            )
            .child(DatePill {
                room_id: self.room_id.clone(),
                // A thread's position isn't the room's.
                live: tl.live && tl.thread_root.is_none(),
                scroll: scroll_controller,
                viewport_height,
                messages: st.messages,
                heights,
            })
            .child(JumpToLatest {
                scroll: scroll_controller,
                content_height,
                viewport_height,
                messages: st.messages,
                my_user_id: my_user_id(),
            })
            .child(ReturnButton {
                scroll: scroll_controller,
                return_to,
                viewport_height,
            })
            .into_element()
    }
}

/// Scroll step for `j` / `k`.
const LINE_PX: f32 = 60.;

/// j/k, Ctrl-d/u, gg/G and `i`, while the room has keyboard focus.
fn use_room_keys(
    mut scroll: ScrollController,
    content_height: State<f32>,
    viewport_height: State<f32>,
    mut compose_focus: State<u64>,
) {
    use_key_commands(move |nav, command| {
        if *nav.area.peek() != Area::Room {
            return;
        }
        let viewport = *viewport_height.peek();
        // Positions are measured from the top: newest content is at max.
        let max = (*content_height.peek() - viewport).max(0.);
        let (_, y) = Into::<(f64, f64)>::into(scroll);
        let by = |dy: f32| f64::from((y as f32 + dy).clamp(0., max));
        match command {
            KeyCommand::Down => {
                scroll.scroll_to_y(by(LINE_PX));
            }
            KeyCommand::Up => {
                scroll.scroll_to_y(by(-LINE_PX));
            }
            KeyCommand::HalfPageDown => {
                scroll.scroll_to_y(by(viewport / 2.));
            }
            KeyCommand::HalfPageUp => {
                scroll.scroll_to_y(by(-viewport / 2.));
            }
            KeyCommand::Top => {
                scroll.scroll_to_y(0.);
            }
            KeyCommand::Bottom => scroll.scroll_to(ScrollPosition::End, Direction::Vertical),
            KeyCommand::FocusComposer => *compose_focus.write() += 1,
            _ => {}
        }
    });
}

/// Scrolls to the pending focus row once it and the rows under it are
/// measured, and highlights it when asked; loads older pages until it is
/// found, the room starts, or the focus's page budget runs out.
fn scroll_to_pending_focus(
    tl: &RoomTimeline,
    heights: State<HashMap<String, f32>>,
    mut flash: State<Option<String>>,
    mut scroll_controller: ScrollController,
    viewport_height: State<f32>,
) {
    let st = tl.state;
    let mut pending_focus = st.pending_focus;
    let Some(focus) = pending_focus.peek().clone() else {
        return;
    };
    let viewport = *viewport_height.peek();
    let all = st.messages.peek();
    let msgs = shown_items(&all);
    let idx = if focus.key == READ_MARKER_KEY {
        // Wherever the SDK put it once its event loaded.
        msgs.iter()
            .position(|item| matches!(item.as_virtual(), Some(VirtualTimelineItem::ReadMarker)))
    } else {
        msgs.iter().position(|item| is_row_key(item, &focus.key))
    };
    match idx {
        Some(idx) => {
            let Some(top) = row_top_from_end(&measured_heights(msgs, &heights.peek()), idx) else {
                return;
            };
            if viewport <= 0. {
                return;
            }
            let key = row_key(&msgs[idx]);
            drop(all);
            pending_focus.set(None);
            // The view's top `margin` above the row's top.
            let distance = top + focus.margin - viewport;
            scroll_controller.scroll_to_distance_from_end(f64::from(distance), focus.flash);
            if !focus.flash {
                return;
            }
            flash.set(Some(key.clone()));
            spawn(async move {
                timer(FLASH).await;
                if flash.peek().as_ref() == Some(&key) {
                    flash.set(None);
                }
            });
        }
        None => {
            drop(all);
            if *st.at_start.peek() || focus.pages_left == Some(0) {
                pending_focus.set(None);
            } else {
                tl.request_page();
            }
        }
    }
}

/// Changes when a message arrives, also one the live timeline hides (a
/// thread reply only updates its root's summary): the replies of all threads.
fn read_stamp(items: &[Arc<TimelineItem>]) -> u64 {
    items
        .iter()
        .filter_map(|item| {
            let msg = item.as_event()?.content().as_msglike()?;
            Some(u64::from(msg.thread_summary.as_ref()?.num_replies))
        })
        .sum()
}

/// The items shown as rows: the SDK keeps the read marker after the last
/// message once all is read, and nothing being new, it isn't shown.
fn shown_items(items: &[Arc<TimelineItem>]) -> &[Arc<TimelineItem>] {
    match items.split_last() {
        Some((last, rest))
            if matches!(last.as_virtual(), Some(VirtualTimelineItem::ReadMarker)) =>
        {
            rest
        }
        _ => items,
    }
}

/// Each item's measured row height, in list order.
fn measured_heights(
    items: &[Arc<TimelineItem>],
    heights: &HashMap<String, f32>,
) -> Vec<Option<f32>> {
    items
        .iter()
        .map(|item| heights.get(&row_key(item)).copied())
        .collect()
}

/// Date divider label for each item starting a new day, from each item's day
/// key (`None`: a virtual item; the item after it gets a label).
fn day_labels(keys: &[Option<String>]) -> Vec<Option<String>> {
    keys.iter()
        .enumerate()
        .map(|(i, curr)| {
            let curr = curr.as_deref()?;
            let prev = i.checked_sub(1).and_then(|p| keys[p].as_deref());
            (prev != Some(curr)).then(|| format_date_label(curr))
        })
        .collect()
}

/// What a row needs from its item besides the item itself.
#[derive(Clone)]
struct RowInfo {
    key: String,
    day: Option<String>,
    group: Option<(String, u64)>,
}

fn row_info(item: &TimelineItem) -> RowInfo {
    RowInfo {
        key: row_key(item),
        day: item.as_event().map(|e| format_date_key(e.timestamp())),
        group: group_key(item),
    }
}

/// Values derived from items in the last render, reused while an item keeps
/// its `Arc` (the SDK gives a new one only to items that changed).
struct ArcMemo<T, V>(HashMap<*const T, (Arc<T>, V)>);

impl<T, V> Default for ArcMemo<T, V> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<T, V: Clone> ArcMemo<T, V> {
    /// `derive` of each item, computed only for items not seen last time.
    /// Holding the `Arc`s keeps their addresses from being reused.
    fn map(&mut self, items: &[Arc<T>], derive: impl Fn(&T) -> V) -> Vec<V> {
        let mut next: HashMap<*const T, (Arc<T>, V)> = HashMap::with_capacity(items.len());
        let values = items
            .iter()
            .map(|item| {
                let ptr = Arc::as_ptr(item);
                let value = match next.get(&ptr).or(self.0.get(&ptr)) {
                    Some((_, v)) => v.clone(),
                    None => derive(item),
                };
                next.insert(ptr, (item.clone(), value.clone()));
                value
            })
            .collect();
        self.0 = next;
        values
    }
}

/// Messages this close in time from one sender join a group.
const GROUP_GAP_MS: u64 = 5 * 60 * 1000;

/// `(sender, timestamp ms)` of a message that can join a group; `None` for
/// anything else (notices, read marker…), which breaks groups.
fn group_key(item: &TimelineItem) -> Option<(String, u64)> {
    let event = item.as_event()?;
    let TimelineItemContent::MsgLike(msg_like) = event.content() else {
        return None;
    };
    // The kinds shown as bubbles.
    if !matches!(
        msg_like.kind,
        MsgLikeKind::Message(_)
            | MsgLikeKind::Poll(_)
            | MsgLikeKind::Redacted
            | MsgLikeKind::UnableToDecrypt(_)
    ) {
        return None;
    }
    Some((event.sender().to_string(), event.timestamp().0.into()))
}

/// Each item's place in its run of consecutive messages from one sender:
/// same sender, at most [`GROUP_GAP_MS`] apart, not across a day divider
/// (`new_day[i]`: item `i` starts a new day).
fn group_positions(keys: &[Option<(String, u64)>], new_day: &[bool]) -> Vec<GroupPosition> {
    let joins = |i: usize| -> bool {
        // Whether item `i` continues the group of item `i - 1`.
        if i == 0 || new_day[i] {
            return false;
        }
        match (&keys[i - 1], &keys[i]) {
            (Some((prev_sender, prev_ts)), Some((sender, ts))) => {
                prev_sender == sender && ts.saturating_sub(*prev_ts) <= GROUP_GAP_MS
            }
            _ => false,
        }
    };
    (0..keys.len())
        .map(|i| GroupPosition {
            first: !joins(i),
            last: i + 1 >= keys.len() || !joins(i + 1),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(sender: &str, minute: u64) -> Option<(String, u64)> {
        Some((sender.to_string(), minute * 60 * 1000))
    }

    fn positions(keys: &[Option<(String, u64)>]) -> Vec<(bool, bool)> {
        group_positions(keys, &vec![false; keys.len()])
            .into_iter()
            .map(|g| (g.first, g.last))
            .collect()
    }

    #[test]
    fn consecutive_messages_from_one_sender_group() {
        let keys = [msg("a", 0), msg("a", 1), msg("a", 2), msg("b", 3)];
        assert_eq!(
            positions(&keys),
            [(true, false), (false, false), (false, true), (true, true)]
        );
    }

    #[test]
    fn a_long_pause_or_a_notice_breaks_the_group() {
        let keys = [msg("a", 0), msg("a", 10), None, msg("a", 11)];
        assert_eq!(
            positions(&keys),
            [(true, true), (true, true), (true, true), (true, true)]
        );
    }

    #[test]
    fn day_labels_mark_the_first_item_of_each_day() {
        let key = |k: &str| Some(k.to_string());
        let keys = [
            key("2026-11-01"),
            key("2026-11-01"),
            None,
            key("2026-11-01"),
            key("2026-11-02"),
        ];
        let labelled: Vec<bool> = day_labels(&keys).iter().map(Option::is_some).collect();
        assert_eq!(labelled, [true, false, false, true, true]);
    }

    #[test]
    fn arc_memo_derives_only_for_new_arcs() {
        use std::cell::Cell;
        let calls = Cell::new(0);
        let derive = |v: &i32| {
            calls.set(calls.get() + 1);
            *v * 2
        };
        let mut memo = ArcMemo::default();
        let mut items: Vec<Arc<i32>> = (1..=3).map(Arc::new).collect();
        assert_eq!(memo.map(&items, derive), [2, 4, 6]);
        assert_eq!(calls.get(), 3);
        // Prepend one new item, keep the others: one derive.
        items.insert(0, Arc::new(10));
        assert_eq!(memo.map(&items, derive), [20, 2, 4, 6]);
        assert_eq!(calls.get(), 4);
        // Replace one item (changed): one derive; dropped items are forgotten.
        items[2] = Arc::new(7);
        items.pop();
        assert_eq!(memo.map(&items, derive), [20, 2, 14]);
        assert_eq!(calls.get(), 5);
        assert_eq!(memo.0.len(), 3);
    }

    #[test]
    fn a_new_day_breaks_the_group() {
        let keys = [msg("a", 0), msg("a", 1)];
        let groups = group_positions(&keys, &[false, true]);
        assert!(groups[0].last && groups[1].first);
    }
}
