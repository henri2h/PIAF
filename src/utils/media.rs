//! Media files: downloading, saving, and describing them (size, duration).

use matrix_sdk::ruma::events::room::MediaSource;
use tokio::fs;

use crate::utils::queries::FetchMediaContent;
pub use crate::utils::queries::media_source_key;

/// MIME type of an image file, from its name's extension.
pub fn image_mime(file_name: &str) -> mime::Mime {
    let ext = std::path::Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase);
    match ext.as_deref() {
        Some("png") => mime::IMAGE_PNG,
        Some("gif") => mime::IMAGE_GIF,
        Some("webp") => "image/webp"
            .parse()
            .unwrap_or(mime::APPLICATION_OCTET_STREAM),
        Some("jpg" | "jpeg") => mime::IMAGE_JPEG,
        _ => mime::APPLICATION_OCTET_STREAM,
    }
}

/// A file picked to send.
pub struct PickedFile {
    pub file_name: String,
    pub mime: mime::Mime,
    pub bytes: Vec<u8>,
}

/// Where an attachment comes from (Android's picker sheet).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum AttachSource {
    Gallery,
    Camera,
    File,
}

/// Asks for a file to send from `source`; `None` when cancelled. Run on tokio.
pub async fn pick_attachment(source: AttachSource) -> Option<PickedFile> {
    #[cfg(target_os = "android")]
    {
        crate::android::attachments::pick(source).await
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = source;
        pick_image("Send an image").await
    }
}

/// Asks for an image file; `None` when cancelled. Run on tokio.
#[cfg(not(target_os = "android"))]
pub async fn pick_image(title: &str) -> Option<PickedFile> {
    let file = rfd::AsyncFileDialog::new()
        .add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"])
        .set_title(title)
        .pick_file()
        .await?;
    let file_name = file.file_name();
    Some(PickedFile {
        mime: image_mime(&file_name),
        bytes: file.read().await,
        file_name,
    })
}

/// Image type and file extension from the bytes' signature.
pub fn sniff_image_mime(bytes: &[u8]) -> (mime::Mime, &'static str) {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => (mime::IMAGE_PNG, "png"),
        [0xFF, 0xD8, 0xFF, ..] => (mime::IMAGE_JPEG, "jpg"),
        [b'G', b'I', b'F', b'8', ..] => (mime::IMAGE_GIF, "gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => ("image/webp".parse().expect("valid mime"), "webp"),
        _ => (mime::APPLICATION_OCTET_STREAM, "bin"),
    }
}

/// Shares an image through the system share sheet (Android); `stem`: its
/// file name without extension. No-op elsewhere.
pub fn share_image(stem: &str, bytes: Vec<u8>) {
    #[cfg(target_os = "android")]
    {
        let (mime, ext) = sniff_image_mime(&bytes);
        crate::android::share::share_file(&format!("{stem}.{ext}"), mime.as_ref(), &bytes);
    }
    #[cfg(not(target_os = "android"))]
    let _ = (stem, bytes);
}

/// Shares several images through one system share sheet (Android); each
/// is (file name without extension, bytes). No-op elsewhere. Blocks on JNI
/// calls and file writes: run it on tokio.
pub fn share_images(files: Vec<(String, Vec<u8>)>) {
    #[cfg(target_os = "android")]
    {
        let files = files
            .into_iter()
            .map(|(stem, bytes)| {
                let (mime, ext) = sniff_image_mime(&bytes);
                (format!("{stem}.{ext}"), mime.to_string(), bytes)
            })
            .collect();
        crate::android::share::share_files(files);
    }
    #[cfg(not(target_os = "android"))]
    let _ = files;
}

/// Queues `bytes` to be sent to the room as a file message, with `caption`
/// (markdown) and `info` (a voice message's duration and waveform…): the
/// timeline shows it at once (local echo, with upload progress) and the send
/// queue uploads it in the background. With `thread_root`, into that thread.
/// Run on tokio.
pub async fn send_attachment(
    room_id: &str,
    thread_root: Option<&str>,
    file_name: &str,
    mime: &mime::Mime,
    bytes: Vec<u8>,
    caption: Option<String>,
    info: Option<matrix_sdk::attachment::AttachmentInfo>,
) {
    use matrix_sdk::attachment::AttachmentConfig;
    use matrix_sdk::ruma::events::room::message::TextMessageEventContent;
    let Some(room) = crate::utils::matrix::get_room(room_id) else {
        tracing::warn!("attachment not sent: room not found");
        return;
    };
    let size = bytes.len();
    let mut config = AttachmentConfig::new();
    config.caption = caption
        .filter(|c| !c.trim().is_empty())
        .map(|c| TextMessageEventContent::markdown(c.trim()));
    config.info = info;
    config.reply = thread_root.and_then(thread_reply);
    room.client().send_queue().enable_upload_progress(true);
    match room
        .send_queue()
        .send_attachment(file_name, mime.clone(), bytes, config)
        .await
    {
        Ok(_) => tracing::info!(%mime, size, "attachment queued"),
        Err(e) => tracing::warn!(%mime, size, "attachment not queued: {e}"),
    }
}

/// Longest side of a photo sent without "Original quality".
const MAX_SIDE: u32 = 2048;
/// Smaller photos go as they are (unless they need rotating).
const SMALL_ENOUGH: usize = 512 * 1024;

/// A picked image made ready to send: turned upright (EXIF orientation) and
/// stripped of its metadata (EXIF can hold where it was taken); unless
/// `original`, shrunk to [`MAX_SIDE`] as JPEG. Also its size, for the event
/// (clients lay it out before downloading it). GIFs and what can't be
/// decoded go unchanged.
pub async fn prepare_image(
    name: String,
    mime: mime::Mime,
    bytes: Vec<u8>,
    original: bool,
) -> (
    String,
    mime::Mime,
    Vec<u8>,
    Option<matrix_sdk::attachment::AttachmentInfo>,
) {
    if mime.type_() != mime::IMAGE || mime.subtype() == mime::GIF {
        return (name, mime, bytes, None);
    }
    let input = bytes.clone();
    let prepared = tokio::task::spawn_blocking(move || shrink(&input, original)).await;
    match prepared {
        Ok(Some((out, width, height, encoded))) => {
            use matrix_sdk::attachment::{AttachmentInfo, BaseImageInfo};
            use matrix_sdk::ruma::UInt;
            let info = AttachmentInfo::Image(BaseImageInfo {
                width: Some(UInt::from(width)),
                height: Some(UInt::from(height)),
                size: UInt::new(out.len() as u64),
                blurhash: None,
                is_animated: Some(false),
            });
            let (name, mime) = match encoded {
                Some((new_mime, ext)) if new_mime != mime => {
                    let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
                    (format!("{stem}.{ext}"), new_mime)
                }
                _ => (name, mime),
            };
            tracing::debug!(before = bytes.len(), after = out.len(), "image prepared");
            (name, mime, out, Some(info))
        }
        _ => (name, mime, bytes, None),
    }
}

/// What [`shrink`] re-encoded to: type and file extension.
type Encoded = Option<(mime::Mime, &'static str)>;

/// `(bytes, width, height, re-encoded to)`; `None` to send as is.
fn shrink(bytes: &[u8], original: bool) -> Option<(Vec<u8>, u32, u32, Encoded)> {
    use image::{DynamicImage, ImageDecoder, ImageReader, metadata::Orientation};
    let mut decoder = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    let upright = orientation == Orientation::NoTransforms;
    img.apply_orientation(orientation);
    let (w, h) = (img.width(), img.height());
    let too_big = !original && (w.max(h) > MAX_SIDE || bytes.len() > SMALL_ENOUGH);
    if upright && !too_big {
        // Unchanged, but its size is still worth sending.
        return Some((bytes.to_vec(), w, h, None));
    }
    if too_big && w.max(h) > MAX_SIDE {
        img = img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle);
    }
    let (w, h) = (img.width(), img.height());
    let mut out = Vec::new();
    // Transparency would turn black in a JPEG: PNG then.
    if img.color().has_alpha() {
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .ok()?;
        return Some((out, w, h, Some((mime::IMAGE_PNG, "png"))));
    }
    let quality = if original { 95 } else { 82 };
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    img.to_rgb8().write_with_encoder(encoder).ok()?;
    Some((out, w, h, Some((mime::IMAGE_JPEG, "jpg"))))
}

/// The relation of a message sent into the thread of `root`. The reply
/// fallback (for clients without threads) points at the root.
fn thread_reply(root: &str) -> Option<matrix_sdk::room::reply::Reply> {
    use matrix_sdk::room::reply::{EnforceThread, Reply};
    use matrix_sdk::ruma::events::room::message::{AddMentions, ReplyWithinThread};
    Some(Reply {
        event_id: matrix_sdk::ruma::OwnedEventId::try_from(root).ok()?,
        enforce_thread: EnforceThread::Threaded(ReplyWithinThread::No),
        add_mentions: AddMentions::No,
    })
}

/// Fetches `source` (from the media cache when possible) and saves it to the
/// downloads folder. Call from the UI.
pub fn download(source: &MediaSource) {
    use freya_query::prelude::QueryCapability;
    let key = media_source_key(source);
    freya::prelude::spawn(async move {
        if let Ok(bytes) = FetchMediaContent.run(&key).await {
            tokio::spawn(async move { save_to_downloads(&bytes).await });
        }
    });
}

/// Opens a message's file (`name`, of type `mime`) in the app the system
/// picks for it: on Android a video player, a document viewer… (through the
/// FileProvider); on desktop the default application, once saved under the
/// downloads folder.
pub fn open(source: &MediaSource, name: String, mime: String) {
    use freya_query::prelude::QueryCapability;
    let key = media_source_key(source);
    if !start_opening(&key) {
        return;
    }
    freya::prelude::spawn(async move {
        let fetched = FetchMediaContent.run(&key).await;
        stop_opening(&key);
        let Ok(bytes) = fetched else {
            tracing::debug!("media download failed");
            return;
        };
        #[cfg(target_os = "android")]
        {
            // JNI calls and the file write block: off the UI thread.
            tokio::task::spawn_blocking(move || {
                crate::android::share::open_file(&name, &mime, &bytes)
            });
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = mime;
            let path = crate::utils::on_tokio(async move { save_as(&name, &bytes).await })
                .await
                .flatten();
            if let Some(path) = path {
                freya::prelude::Platform::get().open_url(path.to_string_lossy().into_owned());
            }
        }
    });
}

static OPENING: std::sync::OnceLock<tokio::sync::watch::Sender<std::collections::HashSet<String>>> =
    std::sync::OnceLock::new();

fn opening_tx() -> &'static tokio::sync::watch::Sender<std::collections::HashSet<String>> {
    OPENING.get_or_init(|| tokio::sync::watch::channel(Default::default()).0)
}

/// Marks `key` as being fetched; false when it already is.
fn start_opening(key: &str) -> bool {
    opening_tx().send_if_modified(|set| set.insert(key.to_string()))
}

fn stop_opening(key: &str) {
    opening_tx().send_if_modified(|set| set.remove(key));
}

/// Whether the media of `media_source_key` is being fetched for opening.
pub fn use_opening(key: &str) -> bool {
    let set = crate::utils::use_watch(&opening_tx().subscribe());
    set.read().contains(key)
}

/// Plays a video: streamed by the in-app player on Android
/// (unencrypted media on a server with authenticated media), else `open`.
pub fn play_video(source: &MediaSource, name: String, mime: String) {
    #[cfg(target_os = "android")]
    if let MediaSource::Plain(mxc) = source {
        let mxc = mxc.clone();
        let (fallback, name, mime) = (source.clone(), name.clone(), mime.clone());
        freya::prelude::spawn(async move {
            let started = crate::utils::on_tokio(async move {
                let (url, token) = stream_url(&mxc).await?;
                tokio::task::spawn_blocking(move || {
                    crate::android::video::play(&url, token.as_deref())
                })
                .await
                .ok()
            })
            .await
            .flatten();
            if started.is_none() {
                tracing::debug!("video streaming unavailable, downloading");
                open(&fallback, name, mime);
            }
        });
        return;
    }
    open(source, name, mime);
}

/// URL and access token to stream `mxc` from (authenticated media); `None`
/// when the server doesn't support it. Run on tokio.
#[cfg(target_os = "android")]
async fn stream_url(mxc: &matrix_sdk::ruma::OwnedMxcUri) -> Option<(String, Option<String>)> {
    use matrix_sdk::ruma::api::{Metadata, client::authenticated_media::get_content};
    let client = crate::utils::matrix::CLIENT.get()?;
    let versions = client.supported_versions().await.ok()?;
    if !get_content::v1::Request::PATH_BUILDER.is_supported(&versions) {
        return None;
    }
    let base = client.homeserver().to_string();
    let (server, id) = mxc.parts().ok()?;
    let url = authenticated_download_url(&base, server.as_str(), id)?;
    Some((url, client.access_token()))
}

/// A JPEG of an unencrypted video's first frame, for videos sent without a
/// thumbnail (bridges): Android reads it from the stream, fetching only what
/// it needs. `None` elsewhere, for encrypted videos, or on failure. Run on
/// tokio; cached by `queries::FetchVideoFrame`.
pub async fn video_frame(source: &MediaSource) -> Option<Vec<u8>> {
    #[cfg(target_os = "android")]
    if let MediaSource::Plain(mxc) = source {
        let (url, token) = stream_url(mxc).await?;
        return tokio::task::spawn_blocking(move || {
            crate::android::video::frame(&url, token.as_deref())
        })
        .await
        .ok()
        .flatten();
    }
    let _ = source;
    None
}

/// The authenticated media download URL (`/_matrix/client/v1/media/download`).
#[cfg(any(target_os = "android", test))]
fn authenticated_download_url(
    homeserver: &str,
    server_name: &str,
    media_id: &str,
) -> Option<String> {
    let valid = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.:[]".contains(c))
    };
    if !valid(server_name) || !valid(media_id) {
        return None;
    }
    Some(format!(
        "{}/_matrix/client/v1/media/download/{server_name}/{media_id}",
        homeserver.trim_end_matches('/')
    ))
}

#[cfg(test)]
mod video_url_tests {
    use super::authenticated_download_url as url;

    #[test]
    fn builds_the_v1_url() {
        assert_eq!(
            url("https://hs.example/", "example.org", "abc_DEF-1").as_deref(),
            Some("https://hs.example/_matrix/client/v1/media/download/example.org/abc_DEF-1")
        );
    }

    #[test]
    fn rejects_path_tricks() {
        assert!(url("https://hs", "a.org", "../x").is_none());
        assert!(url("https://hs", "a.org", "").is_none());
        assert!(url("https://hs", "a/b", "id").is_none());
    }
}

/// Saves `bytes` under the app's downloads folder as `name` (a number added
/// when the name is taken). Returns the file's path.
#[cfg(not(target_os = "android"))]
async fn save_as(name: &str, bytes: &[u8]) -> Option<std::path::PathBuf> {
    let data_dir = crate::utils::matrix::DATA_DIR.get()?;
    let downloads_dir = data_dir.join("downloads");
    fs::create_dir_all(&downloads_dir).await.ok()?;
    // A name only, never a path.
    let name = std::path::Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .unwrap_or("file");
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    let mut path = downloads_dir.join(name);
    for n in 1.. {
        if !fs::try_exists(&path).await.unwrap_or(false) {
            break;
        }
        path = downloads_dir.join(format!("{stem} ({n}){ext}"));
    }
    fs::write(&path, bytes).await.ok()?;
    Some(path)
}

fn media_extension(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG") {
        "png"
    } else if bytes.starts_with(b"\xFF\xD8\xFF") {
        "jpg"
    } else if bytes.starts_with(b"GIF8") {
        "gif"
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        "bin"
    }
}

/// Saves `bytes` under the app's downloads folder, named by time and type.
pub async fn save_to_downloads(bytes: &[u8]) {
    let Some(data_dir) = crate::utils::matrix::DATA_DIR.get() else {
        return;
    };
    let downloads_dir = data_dir.join("downloads");
    let _ = fs::create_dir_all(&downloads_dir).await;
    // Several saves in the same millisecond must not overwrite each other.
    static LAST_TS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = crate::utils::now_ms();
    let ts = match LAST_TS.try_update(
        std::sync::atomic::Ordering::Relaxed,
        std::sync::atomic::Ordering::Relaxed,
        |last| Some(now.max(last + 1)),
    ) {
        Ok(last) | Err(last) => now.max(last + 1),
    };
    let ext = media_extension(bytes);
    let path = downloads_dir.join(format!("media_{}.{}", ts, ext));
    let _ = fs::write(&path, bytes).await;
}

pub fn format_file_size(bytes: u64) -> String {
    if bytes < 1_024 {
        format!("{} B", bytes)
    } else if bytes < 1_024 * 1_024 {
        format!("{:.1} KB", bytes as f64 / 1_024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1_024.0 * 1_024.0))
    }
}

/// `m:ss`, or `h:mm:ss` from an hour.
pub fn format_media_duration(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s >= 3_600 {
        format!("{}:{:02}:{:02}", s / 3_600, (s % 3_600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn sniffs_common_image_types() {
        assert_eq!(super::sniff_image_mime(b"\x89PNG\r\n").1, "png");
        assert_eq!(super::sniff_image_mime(&[0xFF, 0xD8, 0xFF, 0xE0]).1, "jpg");
        assert_eq!(super::sniff_image_mime(b"GIF89a").1, "gif");
        assert_eq!(super::sniff_image_mime(b"RIFF\0\0\0\0WEBPVP8 ").1, "webp");
        assert_eq!(super::sniff_image_mime(b"hello").1, "bin");
    }

    use super::{format_file_size, format_media_duration, image_mime, media_extension};

    #[test]
    fn image_mime_by_extension() {
        assert_eq!(image_mime("a.PNG"), mime::IMAGE_PNG);
        assert_eq!(image_mime("photo.jpeg"), mime::IMAGE_JPEG);
        assert_eq!(image_mime("anim.gif"), mime::IMAGE_GIF);
        assert_eq!(image_mime("x.webp").essence_str(), "image/webp");
        assert_eq!(image_mime("notes"), mime::APPLICATION_OCTET_STREAM);
    }
    use std::time::Duration;

    #[test]
    fn detects_png() {
        // PNG magic: \x89 P N G
        assert_eq!(media_extension(b"\x89PNG\r\n\x1a\nextra"), "png");
    }

    #[test]
    fn detects_jpeg() {
        // JPEG SOI marker: FF D8 FF
        assert_eq!(media_extension(b"\xFF\xD8\xFF\xE0extra"), "jpg");
    }

    #[test]
    fn detects_gif() {
        // GIF87a and GIF89a both start with GIF8
        assert_eq!(media_extension(b"GIF89a..."), "gif");
        assert_eq!(media_extension(b"GIF87a..."), "gif");
    }

    #[test]
    fn detects_webp() {
        // WebP: RIFF????WEBP
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&[0u8; 4]); // file size (ignored)
        bytes.extend_from_slice(b"WEBP");
        bytes.extend_from_slice(b"VP8 extra");
        assert_eq!(media_extension(&bytes), "webp");
    }

    #[test]
    fn unknown_format_returns_bin() {
        assert_eq!(media_extension(b"PK\x03\x04"), "bin"); // zip
        assert_eq!(media_extension(b"unknown data"), "bin");
    }

    #[test]
    fn empty_slice_returns_bin() {
        assert_eq!(media_extension(b""), "bin");
    }

    #[test]
    fn webp_requires_full_12_byte_header() {
        // RIFF present but only 11 bytes — must not panic
        let bytes = b"RIFF\x00\x00\x00\x00WEB";
        assert_eq!(media_extension(bytes), "bin");
    }

    // ── format_file_size ──────────────────────────────────────────────────────

    #[test]
    fn file_size_bytes_boundary() {
        assert_eq!(format_file_size(0), "0 B");
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(1023), "1023 B"); // last byte before KB
    }

    #[test]
    fn file_size_kilobytes() {
        assert_eq!(format_file_size(1024), "1.0 KB");
        assert_eq!(format_file_size(1536), "1.5 KB"); // 1.5 * 1024
        assert_eq!(format_file_size(2048), "2.0 KB");
    }

    #[test]
    fn file_size_megabytes() {
        assert_eq!(format_file_size(1024 * 1024), "1.0 MB");
        assert_eq!(format_file_size(1024 * 1024 * 5), "5.0 MB");
    }

    // ── format_media_duration ─────────────────────────────────────────────────

    #[test]
    fn duration_seconds_only() {
        assert_eq!(format_media_duration(Duration::ZERO), "0:00");
        assert_eq!(format_media_duration(Duration::from_secs(9)), "0:09");
        assert_eq!(format_media_duration(Duration::from_secs(59)), "0:59");
    }

    #[test]
    fn duration_minutes_and_seconds() {
        assert_eq!(format_media_duration(Duration::from_secs(60)), "1:00");
        assert_eq!(format_media_duration(Duration::from_secs(90)), "1:30");
        assert_eq!(format_media_duration(Duration::from_secs(3599)), "59:59");
    }

    #[test]
    fn duration_hours() {
        assert_eq!(format_media_duration(Duration::from_secs(3600)), "1:00:00");
        assert_eq!(format_media_duration(Duration::from_secs(3661)), "1:01:01");
        assert_eq!(format_media_duration(Duration::from_secs(7322)), "2:02:02");
    }
}

/// Bars of a voice message's waveform (MSC1767).
pub const WAVEFORM_BARS: usize = 100;

/// A recording's amplitudes (`getMaxAmplitude`, 0..32767) as at most
/// [`WAVEFORM_BARS`] values in 0..=1024: each the peak of its slice, scaled
/// so the loudest is 1024.
pub fn downsample_waveform(amplitudes: &[i32]) -> Vec<u16> {
    if amplitudes.is_empty() {
        return Vec::new();
    }
    let bars = amplitudes.len().min(WAVEFORM_BARS);
    let peaks: Vec<i32> = (0..bars)
        .map(|i| {
            let start = i * amplitudes.len() / bars;
            let end = ((i + 1) * amplitudes.len() / bars).max(start + 1);
            amplitudes[start..end]
                .iter()
                .copied()
                .max()
                .unwrap_or(0)
                .max(0)
        })
        .collect();
    let loudest = peaks.iter().copied().max().unwrap_or(0);
    if loudest == 0 {
        return vec![0; bars];
    }
    peaks
        .iter()
        .map(|&p| (p as i64 * 1024 / loudest as i64) as u16)
        .collect()
}

/// A clip that stopped at (about) its end: played through.
pub fn playback_finished(position_ms: u64, duration_ms: u64, playing: bool) -> bool {
    !playing && duration_ms > 0 && position_ms + 300 >= duration_ms
}

/// Queues a voice message (`audio/mp4`): `m.audio` with the MSC3245 voice
/// marker, its duration and waveform. Run on tokio.
pub async fn send_voice(
    room_id: &str,
    thread_root: Option<&str>,
    bytes: Vec<u8>,
    duration_ms: u64,
    waveform: Vec<u16>,
) {
    use matrix_sdk::attachment::{AttachmentInfo, BaseAudioInfo};
    let info = AttachmentInfo::Voice(BaseAudioInfo {
        duration: Some(std::time::Duration::from_millis(duration_ms)),
        size: matrix_sdk::ruma::UInt::new(bytes.len() as u64),
        waveform: Some(waveform.iter().map(|&v| v as f32 / 1024.).collect()),
    });
    let mime: mime::Mime = "audio/mp4".parse().expect("valid mime");
    let name = "Voice message.m4a";
    send_attachment(room_id, thread_root, name, &mime, bytes, None, Some(info)).await;
}

#[cfg(test)]
mod voice_tests {
    use super::{WAVEFORM_BARS, downsample_waveform, playback_finished};

    #[test]
    fn short_recordings_keep_one_bar_per_sample() {
        assert_eq!(downsample_waveform(&[0, 100, 200]), vec![0, 512, 1024]);
        assert!(downsample_waveform(&[]).is_empty());
        assert_eq!(downsample_waveform(&[0, 0]), vec![0, 0]);
    }

    #[test]
    fn long_recordings_take_the_peak_of_each_slice() {
        let amplitudes: Vec<i32> = (0..1000).map(|i| i % 10).collect();
        let bars = downsample_waveform(&amplitudes);
        assert_eq!(bars.len(), WAVEFORM_BARS);
        assert!(bars.iter().all(|&b| b == 1024));
        let mut amplitudes = vec![1; 250];
        amplitudes[3] = 32767;
        let bars = downsample_waveform(&amplitudes);
        assert_eq!(bars.len(), WAVEFORM_BARS);
        assert_eq!(bars[1], 1024);
        assert_eq!(bars[50], 0);
        assert!(bars.iter().all(|&b| b <= 1024));
    }

    #[test]
    fn finished_only_when_stopped_at_the_end() {
        assert!(playback_finished(9_900, 10_000, false));
        assert!(!playback_finished(9_900, 10_000, true));
        assert!(!playback_finished(4_000, 10_000, false));
        assert!(!playback_finished(0, 0, false));
    }
}
