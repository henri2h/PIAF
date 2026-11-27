use std::sync::{Arc, OnceLock};

use freya_query::prelude::QueryCapability;
use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
use matrix_sdk::ruma::events::room::MediaSource;

use crate::utils::matrix::CLIENT;
use crate::utils::on_tokio;

/// Serialize a `MediaSource` to a stable string key usable with `FetchMediaContent`.
pub fn media_source_key(source: &MediaSource) -> String {
    matrix_sdk::ruma::exports::serde_json::to_string(source).unwrap_or_default()
}

// At most 4 media downloads run concurrently. Others yield on the main thread
// (via spawn_local / spawn_in_window) until a permit is free, then spawn a tokio
// worker task so the actual I/O never blocks the main thread.
static MEDIA_FETCH_SEM: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();

fn media_semaphore() -> Arc<tokio::sync::Semaphore> {
    MEDIA_FETCH_SEM
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(4)))
        .clone()
}

/// Downloads (or reads from the store) a media item in `format`, on tokio,
/// at most 4 at a time.
async fn fetch_media(source: MediaSource, format: MediaFormat) -> Result<Vec<u8>, ()> {
    let client = CLIENT.get().cloned().ok_or(())?;
    on_tokio(async move {
        let _permit = media_semaphore().acquire_owned().await.map_err(|_| ())?;
        let request = MediaRequestParameters { source, format };
        client
            .media()
            .get_media_content(&request, true)
            .await
            .map_err(|_| ())
    })
    .await
    .ok_or(())?
}

// ---------------------------------------------------------------------------
// Helpers — run directly as parallel tokio tasks, bypassing the sequential
// worker, so many rooms can load their avatars/names concurrently.
// ---------------------------------------------------------------------------

/// A room member's display name (cached for an hour), `None` until loaded.
/// A hook: call it unconditionally.
pub fn use_member_name(room_id: &str, user_id: &str) -> Option<String> {
    use freya_query::prelude::{Query, use_query};
    let query = use_query(
        Query::new(format!("{room_id}\x00{user_id}"), FetchSenderName)
            .stale_time(std::time::Duration::from_secs(3600)),
    );
    query.read().state().ok().cloned()
}

async fn fetch_sender_name_direct(key: &str) -> Result<String, ()> {
    let mut parts = key.splitn(2, '\x00');
    let room_id = parts.next().unwrap_or("").to_owned();
    let user_id = parts.next().unwrap_or("").to_owned();
    let parsed_user = matrix_sdk::ruma::UserId::parse(&user_id).map_err(|_| ())?;
    let room = crate::utils::matrix::get_room(&room_id).ok_or(())?;
    Ok(crate::utils::matrix::member_name(&room, &parsed_user).await)
}

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

/// Fetch the display name of a specific member in a room.
/// Key: `"room_id\x00user_id"` (null-byte separator)
#[derive(Clone, PartialEq, Hash, Eq)]
pub struct FetchSenderName;

impl QueryCapability for FetchSenderName {
    type Ok = String;
    type Err = ();
    type Keys = String; // "room_id\x00user_id"

    async fn run(&self, key: &String) -> Result<String, ()> {
        // Same approach: parallel tokio task per lookup.
        let key = key.clone();
        on_tokio(async move { fetch_sender_name_direct(&key).await })
            .await
            .ok_or(())?
    }
}

/// Fetch raw bytes for a Matrix media item.
/// Key: JSON-serialised `MediaSource` — contains all info needed to decrypt
/// encrypted attachments, and doubles as a stable cache key.
#[derive(Clone, PartialEq, Hash, Eq)]
pub struct FetchMediaContent;

impl QueryCapability for FetchMediaContent {
    type Ok = Vec<u8>;
    type Err = ();
    type Keys = String; // output of `media_source_key()`

    async fn run(&self, key: &String) -> Result<Vec<u8>, ()> {
        let source: MediaSource =
            matrix_sdk::ruma::exports::serde_json::from_str(key).map_err(|_| ())?;
        // Spawn a real tokio task so the semaphore acquire and the download
        // both happen in a tokio context — never on the freya/smol main thread.
        // The freya task only awaits a futures::oneshot, which is smol-safe.
        fetch_media(source, MediaFormat::File).await
    }
}

/// Key format: `"WxH:{json_media_source}"` — encodes requested size + source.
pub fn media_thumbnail_key(source: &MediaSource, width: u32, height: u32) -> String {
    format!("{}x{}:{}", width, height, media_source_key(source))
}

/// Fetch a server-side scaled thumbnail for a Matrix media item.
/// Uses `MediaFormat::Thumbnail` so the server returns a small image.
/// A video's first frame (`media::video_frame`), for videos without a thumbnail.
#[derive(Clone, PartialEq, Hash, Eq)]
pub struct FetchVideoFrame;

impl QueryCapability for FetchVideoFrame {
    type Ok = Vec<u8>;
    type Err = ();
    type Keys = String; // output of `media_source_key()`

    async fn run(&self, key: &String) -> Result<Vec<u8>, ()> {
        let source: MediaSource =
            matrix_sdk::ruma::exports::serde_json::from_str(key).map_err(|_| ())?;
        crate::utils::on_tokio(async move { crate::utils::media::video_frame(&source).await })
            .await
            .flatten()
            .ok_or(())
    }
}

#[derive(Clone, PartialEq, Hash, Eq)]
pub struct FetchMediaThumbnail;

impl QueryCapability for FetchMediaThumbnail {
    type Ok = Vec<u8>;
    type Err = ();
    type Keys = String; // output of `media_thumbnail_key()`

    async fn run(&self, key: &String) -> Result<Vec<u8>, ()> {
        use matrix_sdk::media::MediaThumbnailSettings;
        use matrix_sdk::ruma::UInt;

        // Parse "WxH:{json_source}"
        let (dims, json) = key.split_once(':').ok_or(())?;
        let (w_str, h_str) = dims.split_once('x').ok_or(())?;
        let width: u32 = w_str.parse().map_err(|_| ())?;
        let height: u32 = h_str.parse().map_err(|_| ())?;

        let source: MediaSource =
            matrix_sdk::ruma::exports::serde_json::from_str(json).map_err(|_| ())?;

        let settings = MediaThumbnailSettings::new(
            UInt::new(width as u64).unwrap_or(UInt::MAX),
            UInt::new(height as u64).unwrap_or(UInt::MAX),
        );
        // No thumbnail (a server without them, or the local echo of an
        // upload, only cached whole): the file itself.
        match fetch_media(source.clone(), MediaFormat::Thumbnail(settings)).await {
            Ok(bytes) => Ok(bytes),
            Err(()) => fetch_media(source, MediaFormat::File).await,
        }
    }
}

#[derive(Clone, PartialEq, Hash, Eq)]
pub struct FetchUserDisplayName;

impl QueryCapability for FetchUserDisplayName {
    type Ok = String;
    type Err = ();
    type Keys = ();

    async fn run(&self, _: &()) -> Result<String, ()> {
        let client = CLIENT.get().cloned().ok_or(())?;
        let rx = on_tokio::<Result<String, ()>, _>(async move {
            Ok(crate::utils::matrix::own_display_name(&client).await)
        });
        rx.await.ok_or(())?
    }
}

/// Fetches rooms shared with a given user ID.
/// Uses MSC2666 first, falls back to iterating locally cached rooms.
#[derive(Clone, PartialEq, Hash, Eq)]
pub struct FetchMutualRooms;

impl QueryCapability for FetchMutualRooms {
    type Ok = Vec<String>;
    type Err = ();
    type Keys = String; // user_id

    async fn run(&self, user_id: &String) -> Result<Vec<String>, ()> {
        use ruma::api::client::membership::get_mutual_rooms::unstable::Request as MutualRoomsRequest;

        let client = CLIENT.get().cloned().ok_or(())?;
        let parsed = ruma::UserId::parse(user_id.as_str()).map_err(|_| ())?;

        let rx = on_tokio::<Result<Vec<String>, ()>, _>(async move {
            // Try MSC2666 via the native ruma request.
            if let Ok(resp) = client
                .send(MutualRoomsRequest::new(parsed.to_owned()))
                .await
            {
                return Ok(resp.joined.into_iter().map(|r| r.to_string()).collect());
            }

            // Fallback: iterate locally cached joined rooms.
            let mut result = vec![];
            for room in client.rooms() {
                if let Ok(Some(_)) = room.get_member_no_sync(&parsed).await {
                    result.push(room.room_id().to_string());
                }
            }
            Ok(result)
        });
        rx.await.unwrap_or(Err(()))
    }
}

/// Members with a picture standing in for a room's avatar
/// ([`crate::utils::avatars::members_with_avatar`], at most 2). Key: room id.
#[derive(Clone, PartialEq, Hash, Eq)]
pub struct FetchAvatarMembers;

impl QueryCapability for FetchAvatarMembers {
    type Ok = Vec<crate::utils::avatars::MemberWithAvatar>;
    type Err = ();
    type Keys = String;

    async fn run(&self, room_id: &String) -> Result<Self::Ok, ()> {
        let room_id = room_id.clone();
        on_tokio(async move {
            let room = crate::utils::matrix::get_room(&room_id).ok_or(())?;
            Ok(crate::utils::avatars::members_with_avatar(&room, 2).await)
        })
        .await
        .ok_or(())?
    }
}
