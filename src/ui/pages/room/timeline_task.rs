//! Tokio side of a room's timeline: builds it, applies diffs, runs actions.

use std::collections::HashSet;
use std::sync::Arc;

use futures::StreamExt;
use matrix_sdk::room::Receipts;
use matrix_sdk::ruma::{OwnedEventId, OwnedUserId};
use matrix_sdk_ui::timeline::{
    EmbeddedEvent, RoomExt, Timeline, TimelineDetails, TimelineEventFocusThreadMode,
    TimelineEventItemId, TimelineFocus, TimelineItem, TimelineReadReceiptTracking,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::outgoing::Draft;
use crate::utils::matrix::get_room;

const PAGE_SIZE: u16 = 20;
/// The first page: a screen's worth in one round trip (the cache usually
/// holds a couple of events and a gap, so every page is a network request).
const FIRST_PAGE_SIZE: u16 = 40;
const FOCUS_CONTEXT_EVENTS: u16 = 50;

/// What a timeline shows.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum TimelineMode {
    /// The room's latest messages; threaded replies are hidden (their root
    /// shows a summary).
    Live,
    /// Around this event (a search result, a bookmark).
    Event(String),
    /// The thread of this root event: the root, then its replies.
    Thread(String),
}

impl TimelineMode {
    pub fn thread_root(&self) -> Option<&str> {
        match self {
            Self::Thread(root) => Some(root),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub(super) enum MsgAction {
    React {
        event_id: String,
        key: String,
    },
    Delete {
        event_id: String,
    },
    Send {
        draft: Draft,
    },
    Edit {
        event_id: String,
        draft: Draft,
    },
    Reply {
        reply_event_id: String,
        draft: Draft,
    },
    /// Votes `answers` (ids) in the poll `poll_id`; empty withdraws the vote.
    Vote {
        poll_id: String,
        answers: Vec<String>,
    },
    /// Closes the poll `poll_id` (its creator).
    EndPoll {
        poll_id: String,
        question: String,
    },
    /// Starts a poll (lands in the thread on a thread's timeline).
    SendPoll {
        question: String,
        answers: Vec<String>,
        multiple: bool,
        undisclosed: bool,
    },
    /// The room is on screen at its latest message.
    MarkRead,
    /// The composer has text (or not any more).
    Typing(bool),
}

impl MsgAction {
    /// Server round trips; sends, edits and reactions show a local echo first.
    fn waits_on_server(&self) -> bool {
        matches!(self, Self::Delete { .. } | Self::MarkRead | Self::Typing(_))
    }
}

/// First snapshot of a timeline.
pub(super) struct TimelineInit {
    pub name: String,
    pub is_dm: bool,
    /// The room has messages the user hasn't read: the read marker may be
    /// further back than the first items.
    pub has_unread: bool,
    pub items: Vec<Arc<TimelineItem>>,
}

/// UI-side handle to a running timeline task. Dropping all clones stops it.
#[derive(Clone)]
pub(super) struct TimelineHandle {
    page_tx: Arc<UnboundedSender<()>>,
    action_tx: Arc<UnboundedSender<MsgAction>>,
}

impl PartialEq for TimelineHandle {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.page_tx, &other.page_tx)
    }
}

impl TimelineHandle {
    /// Loads one more page of history; `false` when the task has ended (no
    /// answer will come).
    pub fn paginate(&self) -> bool {
        self.page_tx.send(()).is_ok()
    }

    pub fn actions(&self) -> Arc<UnboundedSender<MsgAction>> {
        self.action_tx.clone()
    }

    /// Sends a read receipt for the latest message (if not already ours).
    pub fn mark_read(&self) {
        let _ = self.action_tx.send(MsgAction::MarkRead);
    }
}

/// Receivers the UI listens on.
pub(super) struct TimelineEvents {
    pub init: futures::channel::oneshot::Receiver<TimelineInit>,
    pub updates: UnboundedReceiver<Vec<Arc<TimelineItem>>>,
    /// Display names of the members typing.
    pub typing: UnboundedReceiver<Vec<String>>,
    /// One message per page request: `true` once the start of the room is reached.
    pub page_done: UnboundedReceiver<bool>,
    /// An action that failed, said for the user ("Couldn't delete the message").
    pub errors: UnboundedReceiver<&'static str>,
    /// Latest replies of threads whose summary came without one: (root, reply).
    pub thread_latest: UnboundedReceiver<(String, EmbeddedEvent)>,
}

/// The task's ends of the channels.
struct TaskIo {
    init: futures::channel::oneshot::Sender<TimelineInit>,
    pages: UnboundedReceiver<()>,
    actions: UnboundedReceiver<MsgAction>,
    updates: UnboundedSender<Vec<Arc<TimelineItem>>>,
    typing: UnboundedSender<Vec<String>>,
    page_done: UnboundedSender<bool>,
    errors: UnboundedSender<&'static str>,
    thread_latest: UnboundedSender<(String, EmbeddedEvent)>,
}

pub(super) fn spawn_timeline(
    room_id: String,
    mode: TimelineMode,
) -> (TimelineHandle, TimelineEvents) {
    let (page_tx, pages) = unbounded_channel();
    let (action_tx, actions) = unbounded_channel();
    let (update_tx, updates) = unbounded_channel();
    let (typing_tx, typing) = unbounded_channel();
    let (page_done_tx, page_done) = unbounded_channel();
    let (error_tx, errors) = unbounded_channel();
    let (thread_latest_tx, thread_latest) = unbounded_channel();
    let (init_tx, init) = futures::channel::oneshot::channel();

    let io = TaskIo {
        init: init_tx,
        pages,
        actions,
        updates: update_tx,
        typing: typing_tx,
        page_done: page_done_tx,
        errors: error_tx,
        thread_latest: thread_latest_tx,
    };
    tokio::task::spawn(run(room_id, mode, io));

    let handle = TimelineHandle {
        page_tx: Arc::new(page_tx),
        action_tx: Arc::new(action_tx),
    };
    let events = TimelineEvents {
        init,
        updates,
        typing,
        page_done,
        errors,
        thread_latest,
    };
    (handle, events)
}

async fn run(room_id: String, mode: TimelineMode, mut io: TaskIo) {
    use crate::logging::PERF;
    let started = std::time::Instant::now();
    let Some(room) = get_room(&room_id) else {
        return;
    };
    let name = room
        .display_name()
        .await
        .map(|n| n.to_string())
        .unwrap_or_else(|_| room_id.clone());
    let dm = room.is_dm();
    tracing::debug!(target: PERF, ms = started.elapsed().as_millis() as u64, "timeline: room name");

    let Some(focus) = timeline_focus(&mode) else {
        return;
    };
    let builder = room
        .timeline_builder()
        .track_read_marker_and_receipts(TimelineReadReceiptTracking::MessageLikeEvents)
        .with_focus(focus);

    let has_unread =
        room.num_unread_messages() > 0 || room.unread_notification_counts().notification_count > 0;
    let Ok(timeline) = builder.build().await else {
        let _ = io.init.send(TimelineInit {
            name,
            is_dm: dm,
            has_unread,
            items: vec![],
        });
        return;
    };
    tracing::debug!(target: PERF, ms = started.elapsed().as_millis() as u64, "timeline: built");
    let timeline = Arc::new(timeline);
    let (items, mut stream) = timeline.subscribe().await;
    tracing::debug!(target: PERF, ms = started.elapsed().as_millis() as u64, items = items.len(), "timeline: first items");
    let (_typing_guard, mut typing_broadcast) = room.subscribe_to_typing_notifications();

    let mut tl_items: Vec<Arc<TimelineItem>> = items.iter().cloned().collect();
    let mut replies = ReplyDetails::default();
    replies.fetch_missing(&timeline, &tl_items);
    let mut threads = ThreadLatest::default();
    threads.fetch_missing(&timeline, &tl_items, &io.thread_latest);
    let _ = io.init.send(TimelineInit {
        name,
        is_dm: dm,
        has_unread,
        items: tl_items.clone(),
    });
    tracing::debug!(target: PERF, ms = started.elapsed().as_millis() as u64, "timeline: init sent");

    let mut first_page = true;
    loop {
        tokio::select! {
            biased;
            page = io.pages.recv() => {
                if page.is_none() { break; }
                // Beside the loop: a page is a network round trip, and the
                // timeline's diffs (the page's events) must reach the UI
                // meanwhile, not after the next page.
                // Always answer: a page can add no visible items (no diff), and
                // the UI would otherwise wait with its spinner forever.
                let size = if std::mem::take(&mut first_page) { FIRST_PAGE_SIZE } else { PAGE_SIZE };
                let (timeline, page_done) = (timeline.clone(), io.page_done.clone());
                tokio::spawn(async move {
                    let page_started = std::time::Instant::now();
                    let hit_start = timeline.paginate_backwards(size).await.unwrap_or(false);
                    tracing::debug!(target: PERF, ms = page_started.elapsed().as_millis() as u64, since_open_ms = started.elapsed().as_millis() as u64, hit_start, "timeline: page");
                    let _ = page_done.send(hit_start);
                });
            }
            action = io.actions.recv() => {
                let Some(action) = action else { break; };
                if action.waits_on_server() {
                    // Beside the loop: a send's local echo must not queue behind
                    // a round trip.
                    let (timeline, room, errors) = (timeline.clone(), room.clone(), io.errors.clone());
                    let mode = mode.clone();
                    tokio::spawn(async move {
                        if let Err(message) = run_action(&timeline, &room, &mode, action).await {
                            let _ = errors.send(message);
                        }
                    });
                } else if let Err(message) = run_action(&timeline, &room, &mode, action).await {
                    let _ = io.errors.send(message);
                }
            }
            typing = typing_broadcast.recv() => {
                if let Ok(users) = typing {
                    let _ = io.typing.send(member_names(&room, users).await);
                }
            }
            diffs = stream.next() => {
                let Some(diffs) = diffs else { break; };
                tracing::debug!(target: crate::logging::PERF, diffs = diffs.len(), items = tl_items.len(), "timeline update");
                for diff in diffs { crate::utils::timeline_diff::apply_diff(&mut tl_items, diff); }
                replies.fetch_missing(&timeline, &tl_items);
                threads.fetch_missing(&timeline, &tl_items, &io.thread_latest);
                let _ = io.updates.send(tl_items.clone());
            }
        }
    }
    // Leaving the room page stops "typing…" for the others.
    let _ = room.typing_notice(false).await;
}

/// The SDK focus for `mode`; `None` for an unparsable event id.
fn timeline_focus(mode: &TimelineMode) -> Option<TimelineFocus> {
    let event_id = |s: &str| OwnedEventId::try_from(s).ok();
    Some(match mode {
        // Threads open in their own timeline (`Thread`), like Element.
        TimelineMode::Live => TimelineFocus::Live {
            hide_threaded_events: true,
        },
        TimelineMode::Event(target) => TimelineFocus::Event {
            target: event_id(target)?,
            num_context_events: FOCUS_CONTEXT_EVENTS,
            thread_mode: TimelineEventFocusThreadMode::Automatic {
                hide_threaded_events: true,
            },
        },
        TimelineMode::Thread(root) => TimelineFocus::Thread {
            root_event_id: event_id(root)?,
        },
    })
}

/// Display names of `users` in `room`, else their localpart.
async fn member_names(room: &matrix_sdk::Room, users: Vec<OwnedUserId>) -> Vec<String> {
    let mut names = Vec::with_capacity(users.len());
    for uid in users {
        names.push(crate::utils::matrix::member_name(room, &uid).await);
    }
    names
}

/// Replies whose quoted message isn't in the timeline: their details are
/// fetched once (the SDK only marks them `Unavailable`).
#[derive(Default)]
struct ReplyDetails {
    requested: HashSet<OwnedEventId>,
}

impl ReplyDetails {
    fn fetch_missing(&mut self, timeline: &Arc<Timeline>, items: &[Arc<TimelineItem>]) {
        for item in items {
            let Some(event) = item.as_event() else {
                continue;
            };
            let Some(msg) = event.content().as_msglike() else {
                continue;
            };
            let Some(reply) = &msg.in_reply_to else {
                continue;
            };
            let Some(event_id) = event.event_id() else {
                continue;
            };
            if !matches!(reply.event, TimelineDetails::Unavailable)
                || !self.requested.insert(event_id.to_owned())
            {
                continue;
            }
            let (timeline, event_id) = (timeline.clone(), event_id.to_owned());
            tokio::spawn(async move {
                if let Err(e) = timeline.fetch_details_for_event(&event_id).await {
                    tracing::debug!("reply details for {event_id}: {e}");
                }
            });
        }
    }
}

/// Thread roots whose summary has no latest reply (the SDK couldn't load
/// it): fetched once per reply count, from the thread's relations.
#[derive(Default)]
struct ThreadLatest {
    requested: HashSet<(OwnedEventId, u32)>,
}

impl ThreadLatest {
    fn fetch_missing(
        &mut self,
        timeline: &Arc<Timeline>,
        items: &[Arc<TimelineItem>],
        out: &UnboundedSender<(String, EmbeddedEvent)>,
    ) {
        for item in items {
            let Some(event) = item.as_event() else {
                continue;
            };
            let Some(summary) = event
                .content()
                .as_msglike()
                .and_then(|m| m.thread_summary.as_ref())
            else {
                continue;
            };
            let Some(root) = event.event_id() else {
                continue;
            };
            if !matches!(summary.latest_event, TimelineDetails::Unavailable)
                || summary.num_replies == 0
                || !self
                    .requested
                    .insert((root.to_owned(), summary.num_replies))
            {
                continue;
            }
            let (timeline, root, out) = (timeline.clone(), root.to_owned(), out.clone());
            tokio::spawn(async move {
                match latest_thread_reply(&timeline, &root).await {
                    Ok(Some(reply)) => {
                        let _ = out.send((root.to_string(), reply));
                    }
                    Ok(None) => {}
                    Err(e) => tracing::debug!("latest reply of thread {root}: {e}"),
                }
            });
        }
    }
}

/// The newest event of the thread rooted at `root`, from the server.
async fn latest_thread_reply(
    timeline: &Timeline,
    root: &OwnedEventId,
) -> Result<Option<EmbeddedEvent>, matrix_sdk::Error> {
    use matrix_sdk::room::{IncludeRelations, RelationsOptions};
    use matrix_sdk::ruma::api::Direction;
    use matrix_sdk::ruma::events::relation::RelationType;
    let options = RelationsOptions {
        dir: Direction::Backward,
        limit: Some(1u32.into()),
        include_relations: IncludeRelations::RelationsOfType(RelationType::Thread),
        ..Default::default()
    };
    let relations = timeline.room().relations(root.clone(), options).await?;
    let Some(event) = relations.chunk.into_iter().next() else {
        return Ok(None);
    };
    Ok(timeline.make_replied_to(event).await.ok().flatten())
}

/// The room's newest event (thread replies included, though the live
/// timeline hides them), for an unthreaded receipt covering everything.
async fn room_latest_event(room: &matrix_sdk::Room) -> Option<OwnedEventId> {
    let (cache, _drop_handles) = room.event_cache().await.ok()?;
    cache
        .rfind_map_event_in_memory_by(|event| event.event_id().map(ToOwned::to_owned))
        .await
        .ok()
        .flatten()
}

/// Runs `action`; `Err` is the message to show when it failed.
async fn run_action(
    timeline: &Timeline,
    room: &matrix_sdk::Room,
    mode: &TimelineMode,
    action: MsgAction,
) -> Result<(), &'static str> {
    let event_id = |s: &str| OwnedEventId::try_from(s).ok();
    match action {
        MsgAction::React { event_id: eid, key } => {
            let eid = event_id(&eid).ok_or("Couldn't react to the message")?;
            timeline
                .toggle_reaction(&TimelineEventItemId::EventId(eid), &key)
                .await
                .map_err(|_| "Couldn't react to the message")?;
        }
        MsgAction::Delete { event_id: eid } => {
            let eid = event_id(&eid).ok_or("Couldn't delete the message")?;
            room.redact(&eid, None, None)
                .await
                .map_err(|_| "Couldn't delete the message")?;
        }
        MsgAction::Send { draft } => {
            timeline
                .send(draft.content().with_relation(None).into())
                .await
                .map_err(|_| "Couldn't send the message")?;
            stop_typing(room);
            notify_sync();
        }
        MsgAction::Vote { poll_id, answers } => {
            use matrix_sdk::ruma::events::poll::unstable_response::UnstablePollResponseEventContent;
            let eid = event_id(&poll_id).ok_or("Couldn't send your vote")?;
            timeline
                .send(UnstablePollResponseEventContent::new(answers, eid).into())
                .await
                .map_err(|_| "Couldn't send your vote")?;
        }
        MsgAction::EndPoll { poll_id, question } => {
            use matrix_sdk::ruma::events::poll::unstable_end::UnstablePollEndEventContent;
            let eid = event_id(&poll_id).ok_or("Couldn't end the poll")?;
            let text = format!("The poll has ended: {question}");
            timeline
                .send(UnstablePollEndEventContent::new(text, eid).into())
                .await
                .map_err(|_| "Couldn't end the poll")?;
        }
        MsgAction::SendPoll {
            question,
            answers,
            multiple,
            undisclosed,
        } => {
            use matrix_sdk::ruma::events::poll::unstable_start::UnstablePollStartEventContent;
            let poll = crate::utils::polls::new_poll(&question, &answers, multiple, undisclosed)
                .ok_or("A poll needs a question and two answers")?;
            timeline
                .send(UnstablePollStartEventContent::New(poll).into())
                .await
                .map_err(|_| "Couldn't send the poll")?;
            notify_sync();
        }
        MsgAction::Edit {
            event_id: eid,
            draft,
        } => {
            use matrix_sdk::room::edit::EditedContent;
            let eid = event_id(&eid).ok_or("Couldn't edit the message")?;
            timeline
                .edit(
                    &TimelineEventItemId::EventId(eid),
                    EditedContent::RoomMessage(draft.content()),
                )
                .await
                .map_err(|_| "Couldn't edit the message")?;
            notify_sync();
        }
        MsgAction::Reply {
            reply_event_id,
            draft,
        } => {
            let eid = event_id(&reply_event_id).ok_or("Couldn't send the reply")?;
            timeline
                .send_reply(draft.content(), eid)
                .await
                .map_err(|_| "Couldn't send the reply")?;
            stop_typing(room);
            notify_sync();
        }
        MsgAction::MarkRead if mode.thread_root().is_some() => {
            // A threaded receipt, on the thread's latest event.
            use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
            let receipt = if crate::utils::prefs::SEND_READ_RECEIPTS.get() {
                ReceiptType::Read
            } else {
                ReceiptType::ReadPrivate
            };
            if timeline.mark_as_read(receipt).await.is_ok_and(|sent| sent) {
                notify_sync();
            }
        }
        MsgAction::MarkRead => {
            // The read receipt (for the others and the unread counts) and the
            // fully-read marker: the "New messages" line and where the room
            // opens next time. Both are no-ops when already on the latest event.
            // Unthreaded, on the room's newest event: hidden thread replies
            // count as read too, as before threads were hidden.
            let latest = match room_latest_event(room).await {
                Some(latest) => latest,
                None => match timeline.latest_event_id().await {
                    Some(latest) => latest,
                    None => return Ok(()),
                },
            };
            let receipts = Receipts::new().fully_read_marker(latest.clone());
            let receipts = if crate::utils::prefs::SEND_READ_RECEIPTS.get() {
                receipts.public_read_receipt(latest)
            } else {
                receipts.private_read_receipt(latest)
            };
            if timeline.send_multiple_receipts(receipts).await.is_ok() {
                notify_sync();
            }
        }
        MsgAction::Typing(typing) => {
            // Turned off: still clear a "typing…" sent before.
            if !typing || crate::utils::prefs::SEND_TYPING.get() {
                let _ = room.typing_notice(typing).await;
            }
        }
    }
    Ok(())
}

/// "Typing…" off for the others, without holding up the send.
fn stop_typing(room: &matrix_sdk::Room) {
    let room = room.clone();
    tokio::spawn(async move {
        let _ = room.typing_notice(false).await;
    });
}

fn notify_sync() {
    let _ = crate::SYNC_TX.get().expect("not initialized").send(());
}
