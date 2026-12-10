//! A strip under the app bar with the latest pinned message; a tap scrolls to it.

use freya::prelude::*;
use futures::StreamExt;

use crate::ui::components::HoverableExt;
use crate::utils::room_preview::event_preview;
use crate::utils::{on_tokio, use_app_colors, use_watch_tick};

#[derive(PartialEq)]
pub(super) struct PinnedBanner {
    pub room_id: String,
}

/// The room's pinned event ids, oldest first.
fn pinned_ids(room_id: &str) -> Vec<String> {
    crate::utils::matrix::get_room(room_id)
        .and_then(|room| room.pinned_event_ids())
        .unwrap_or_default()
        .iter()
        .map(|id| id.to_string())
        .collect()
}

/// Mirrors the room's pinned events into `pinned` while mounted.
fn watch_pinned(room_id: String, mut pinned: State<Vec<String>>) {
    let Some(room) = crate::utils::matrix::get_room(&room_id) else {
        return;
    };
    let (tx, mut values) = futures::channel::mpsc::unbounded::<Vec<String>>();
    let (_stop, mut stopped) = futures::channel::oneshot::channel::<()>();
    tokio::spawn(async move {
        // Not in the sliding sync state yet: ask the server once.
        if room.pinned_event_ids().is_none()
            && let Ok(Some(ids)) = room.load_pinned_events().await
        {
            let _ = tx.unbounded_send(ids.iter().map(|id| id.to_string()).collect());
        }
        let mut stream = Box::pin(room.pinned_event_ids_stream());
        loop {
            tokio::select! {
                ids = stream.next() => {
                    let Some(ids) = ids else { break };
                    let ids = ids.iter().map(|id| id.to_string()).collect();
                    if tx.unbounded_send(ids).is_err() { break; }
                }
                _ = &mut stopped => break,
            }
        }
    });
    spawn(async move {
        let _stop = _stop;
        while let Some(ids) = values.next().await {
            if *pinned.peek() != ids {
                pinned.set(ids);
            }
        }
    });
}

/// One-line preview of a room's event, fetched off the UI thread.
async fn preview(room_id: String, event_id: String) -> Option<String> {
    on_tokio(async move {
        let room = crate::utils::matrix::get_room(&room_id)?;
        let event_id = matrix_sdk::ruma::OwnedEventId::try_from(event_id).ok()?;
        let event = room.load_or_fetch_event(&event_id, None).await.ok()?;
        let (body, _) = event_preview(event.raw())?;
        Some(body.lines().next().unwrap_or_default().to_string())
    })
    .await
    .flatten()
}

impl Component for PinnedBanner {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let room_id = self.room_id.clone();
        let tick = use_watch_tick(crate::SYNC_RX.get().expect("not initialized"));
        let mut pinned = use_state({
            let room_id = room_id.clone();
            move || pinned_ids(&room_id)
        });
        let text = use_state(|| None::<(String, String)>);
        use_hook({
            let room_id = room_id.clone();
            move || watch_pinned(room_id, pinned)
        });
        // Sync ticks: the stream misses state loaded before it started.
        use_side_effect_with_deps(&*tick.read(), {
            let room_id = room_id.clone();
            move |_| {
                let ids = pinned_ids(&room_id);
                if !ids.is_empty() && *pinned.peek() != ids {
                    pinned.set(ids);
                }
            }
        });
        let latest = pinned.read().last().cloned();
        use_side_effect_with_deps(&latest, {
            let room_id = room_id.clone();
            move |latest| {
                let mut text = text;
                let Some(event_id) = latest.clone() else {
                    text.set(None);
                    return;
                };
                let room_id = room_id.clone();
                spawn(async move {
                    let body = preview(room_id, event_id.clone())
                        .await
                        .unwrap_or_else(|| "Pinned message".to_string());
                    text.set(Some((event_id, body)));
                });
            }
        });

        let count = pinned.read().len();
        let shown = text.read().clone();
        let Some((event_id, body)) = shown.filter(|_| count > 0) else {
            return rect().into_element();
        };
        let title = if count > 1 {
            format!("Pinned messages ({count})")
        } else {
            "Pinned message".to_string()
        };
        rect()
            .horizontal()
            .width(Size::fill())
            .content(Content::Flex)
            .padding(Gaps::new(6., 16., 6., 16.))
            .spacing(12.)
            .cross_align(Alignment::Center)
            .background(c.surface_container)
            .on_press(move |_| super::focus::focus_event(&room_id, &event_id))
            .child(
                SvgViewer::new(freya_icons::lucide::pin())
                    .color(c.primary)
                    .width(Size::px(18.))
                    .height(Size::px(18.)),
            )
            .child(
                rect()
                    .vertical()
                    .width(Size::flex(1.))
                    .child(
                        label()
                            .text(title)
                            .font_size(12.)
                            .font_weight(FontWeight::MEDIUM)
                            .color(c.primary),
                    )
                    .child(
                        label()
                            .width(Size::fill())
                            .text(body)
                            .max_lines(1)
                            .text_overflow(TextOverflow::Ellipsis)
                            .font_size(14.)
                            .color(c.on_surface),
                    ),
            )
            .hoverable(Size::fill(), Size::auto(), 0.)
            .into_element()
    }
}
