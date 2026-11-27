//! What the gallery does with picked images: save, share, delete. Run them
//! from a Freya `spawn`; the blocking parts go to tokio.

use std::sync::Arc;

use freya_query::prelude::QueryCapability;
use matrix_sdk::ruma::OwnedEventId;

use crate::utils::media::{save_to_downloads, share_images};
use crate::utils::on_tokio;
use crate::utils::queries::{FetchMediaContent, media_source_key};
use crate::utils::timeline_media::{MediaContent, MediaEntry};

/// (can redact own messages, can redact others') in the room.
pub(super) async fn redaction_rights(room_id: &str) -> (bool, bool) {
    let room_id = room_id.to_string();
    on_tokio(async move {
        let room = crate::utils::matrix::get_room(&room_id)?;
        let me = room.client().user_id()?.to_owned();
        let levels = room.power_levels_or_default().await;
        Some((
            levels.user_can_redact_own_event(&me),
            levels.user_can_redact_event_of_other(&me),
        ))
    })
    .await
    .flatten()
    .unwrap_or((false, false))
}

/// Fetches the image of each entry (from the media cache when possible).
async fn fetch(entries: &[Arc<MediaEntry>]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in entries {
        let MediaContent::Image { source, .. } = &entry.content else {
            continue;
        };
        match FetchMediaContent.run(&media_source_key(source)).await {
            Ok(bytes) => out.push((entry.key.replace(['$', ':', '/', '#'], ""), bytes)),
            Err(()) => tracing::warn!("gallery: an image could not be fetched"),
        }
    }
    out
}

/// Saves the images to the downloads folder; how many were saved.
pub(super) async fn save(entries: &[Arc<MediaEntry>]) -> usize {
    let files = fetch(entries).await;
    on_tokio(async move {
        for (_, bytes) in &files {
            save_to_downloads(bytes).await;
        }
        files.len()
    })
    .await
    .unwrap_or(0)
}

/// Offers the images in the system share sheet; how many were handed over.
pub(super) async fn share(entries: &[Arc<MediaEntry>]) -> usize {
    let files = fetch(entries).await;
    let count = files.len();
    if count == 0 {
        return 0;
    }
    on_tokio(async move { share_images(files) }).await;
    count
}

/// Redacts the messages; how many failed.
pub(super) async fn delete(room_id: &str, event_ids: Vec<String>) -> usize {
    let room_id = room_id.to_string();
    on_tokio(async move {
        let Some(room) = crate::utils::matrix::get_room(&room_id) else {
            return event_ids.len();
        };
        let mut failed = 0;
        for id in event_ids {
            let Ok(id) = OwnedEventId::try_from(id) else {
                failed += 1;
                continue;
            };
            if room.redact(&id, None, None).await.is_err() {
                failed += 1;
            }
        }
        failed
    })
    .await
    .unwrap_or(0)
}
