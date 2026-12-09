use freya::prelude::*;
use matrix_sdk::ruma::events::room::{MediaSource, message::MessageType};

use crate::ui::components::{HoverableExt, MediaThumbnail, ViewerSource};
use crate::utils::const_values::AppColors;
use crate::utils::media::{self, format_file_size, format_media_duration};
use crate::utils::timeline_media::{caption, formatted_html, forward_split, media_name};

use super::PressGuard;
use super::audio_message::AudioMessage;
use super::body::text_body;
use super::link_preview::LinkPreview;
use super::opening::OpeningIcon;
use super::video_frame::VideoFrame;
use crate::utils::url_preview;

pub(super) const MEDIA_W: f32 = 240.;
const MEDIA_H: f32 = 180.;
/// Height range of an image in the timeline (very tall or wide ones are cropped).
const MEDIA_MIN_H: f32 = 120.;
const MEDIA_MAX_H: f32 = 320.;

/// Frame of an image in the timeline: full width, height from its aspect
/// ratio (when known), within [`MEDIA_MIN_H`]..[`MEDIA_MAX_H`].
#[cfg(test)]
pub(super) fn media_size(width: Option<u64>, height: Option<u64>) -> (f32, f32) {
    media_size_in(MEDIA_W, width, height)
}

/// [`media_size`] for a frame `frame_w` wide (a feed card's, not a bubble's).
pub(super) fn media_size_in(frame_w: f32, width: Option<u64>, height: Option<u64>) -> (f32, f32) {
    let scale = frame_w / MEDIA_W;
    match (width, height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => (
            frame_w,
            (frame_w * h as f32 / w as f32).clamp(MEDIA_MIN_H * scale, MEDIA_MAX_H * scale),
        ),
        _ => (frame_w, MEDIA_H * scale),
    }
}

/// What a message bubble shows.
pub(super) struct ContentCtx<'a> {
    pub room_id: &'a str,
    /// The event's ID, else its transaction's (local echo): caches its images.
    pub item_key: String,
    /// Not sent yet (local echo): `Some(fraction)` of its upload once known.
    pub uploading: Option<Option<f32>>,
    pub sender_name: &'a str,
    pub is_me: bool,
    pub image_viewer: State<Option<String>>,
    pub guard: PressGuard,
    /// Width of pictures and videos (wider in a feed card than a bubble).
    pub media_w: f32,
    /// A picture's caption from the edges: a bubble's padding (the picture
    /// fills the bubble); none in a feed card, aligned with its text.
    pub caption_inset: f32,
}

/// Body of a message bubble; `None` for message types not shown.
pub(super) fn message_content(
    msgtype: &MessageType,
    cx: ContentCtx,
    c: AppColors,
) -> Option<Element> {
    let ContentCtx {
        room_id,
        item_key: key,
        uploading,
        sender_name,
        is_me,
        mut image_viewer,
        guard,
        media_w,
        caption_inset,
    } = cx;
    let text_color = if is_me {
        c.bubble_me_text
    } else {
        c.bubble_other_text
    };
    // On our own (primary) bubble the text colour, told apart by the underline.
    let link_color = if is_me { text_color } else { c.primary };
    // Without a bridge's forward notice: the row marks it.
    let body = forward_split(msgtype).1;
    let html = formatted_html(msgtype);
    // A media caption is text like any other: markdown, links, mentions.
    let cap_view = |cap: Option<String>| -> Option<Element> {
        cap.map(|cap| text_body(room_id, &cap, html, text_color, link_color))
    };
    Some(match msgtype {
        MessageType::Text(_) => {
            let text = text_body(room_id, body, html, text_color, link_color);
            match url_preview::url_to_preview(room_id, body) {
                Some(url) => rect()
                    .vertical()
                    .spacing(6.)
                    .child(text)
                    .child(LinkPreview {
                        url: url.to_owned(),
                        is_me,
                        guard,
                        colors: c,
                    })
                    .into_element(),
                None => text,
            }
        }
        // Bots' messages: same text, a step quieter.
        MessageType::Notice(_) => text_body(
            room_id,
            body,
            html,
            if is_me {
                text_color
            } else {
                c.on_surface_variant
            },
            link_color,
        ),
        // "/me waves": the sender's name, then the action.
        MessageType::Emote(_) => text_body(
            room_id,
            &format!("* {sender_name} {body}"),
            None,
            text_color,
            link_color,
        ),
        MessageType::Image(img) => {
            let open_key = key.clone();
            let (w, h) = media_size_in(
                media_w,
                img.info.as_ref().and_then(|i| i.width).map(u64::from),
                img.info.as_ref().and_then(|i| i.height).map(u64::from),
            );
            rect()
                .vertical()
                .spacing(6.)
                .child(
                    media_frame(
                        w,
                        h,
                        MediaThumbnail {
                            item_key: key,
                            blurhash: img.info.as_ref().and_then(|i| i.blurhash.clone()),
                            thumbnail_source: img
                                .info
                                .as_ref()
                                .and_then(|i| i.thumbnail_source.clone())
                                .map(ViewerSource::Remote),
                            fallback_source: Some(ViewerSource::Remote(img.source.clone())),
                            thumb_size: Some((400, 300)),
                        },
                    )
                    .maybe_child(uploading.map(|progress| upload_overlay(w, h, progress)))
                    .on_press(move |_| {
                        if guard.allows() {
                            image_viewer.set(Some(open_key.clone()));
                        }
                    })
                    .hoverable(Size::px(w), Size::px(h), 0.),
                )
                // The image fills the bubble edge to edge; its caption keeps the padding.
                .maybe_child(cap_view(caption(body, img.filename.as_deref())).map(|cap| {
                    rect()
                        .padding(Gaps::new(0., caption_inset, 0., caption_inset))
                        .child(cap)
                }))
                .into_element()
        }
        MessageType::File(f) => with_caption(
            file_attachment(
                freya_icons::lucide::file(),
                media_name(body, f.filename.as_deref(), "File"),
                f.info
                    .as_ref()
                    .and_then(|i| i.size)
                    .map(|s| format_file_size(s.into())),
                &f.source,
                file_mime(
                    f.info.as_ref().and_then(|i| i.mimetype.as_deref()),
                    "application/octet-stream",
                ),
                is_me,
                guard,
                c,
            ),
            cap_view(caption(body, f.filename.as_deref())),
        ),
        MessageType::Audio(a) => {
            let details = a.audio.as_ref();
            let waveform = details
                .map(|d| {
                    d.waveform
                        .iter()
                        .map(|v| u64::from(v.get()).min(1024) as u16)
                        .collect::<Vec<_>>()
                })
                .filter(|w| !w.is_empty());
            let duration_ms = a
                .info
                .as_ref()
                .and_then(|i| i.duration)
                .or(details.map(|d| d.duration))
                .map(|d| d.as_millis() as u64);
            with_caption(
                AudioMessage {
                    item_key: key,
                    source: a.source.clone(),
                    name: a
                        .voice
                        .is_none()
                        .then(|| media_name(body, a.filename.as_deref(), "Audio")),
                    mime: file_mime(
                        a.info.as_ref().and_then(|i| i.mimetype.as_deref()),
                        "audio/mpeg",
                    ),
                    duration_ms,
                    waveform,
                    is_me,
                    guard,
                }
                .into_element(),
                // A voice message's body is its name ("Voice message.ogg"), never a caption.
                cap_view(
                    a.voice
                        .is_none()
                        .then(|| caption(body, a.filename.as_deref()))
                        .flatten(),
                ),
            )
        }
        MessageType::Video(v) => {
            // The duration on the picture, else the size (bridges send neither
            // a thumbnail nor a duration; a frame can't always be read).
            let badge = v
                .info
                .as_ref()
                .and_then(|i| i.duration)
                .map(format_media_duration)
                .or_else(|| {
                    v.info
                        .as_ref()
                        .and_then(|i| i.size)
                        .map(|s| media::format_file_size(u64::from(s)))
                });
            let thumbnail = v.info.as_ref().and_then(|i| i.thumbnail_source.clone());
            // The event's size: a portrait video gets a portrait frame.
            let (w, h) = media_size_in(
                media_w,
                v.info.as_ref().and_then(|i| i.width).map(u64::from),
                v.info.as_ref().and_then(|i| i.height).map(u64::from),
            );
            // Without a thumbnail (bridges send none): a frame read from the
            // stream, where it can be (Android, unencrypted).
            let picture: Option<Element> = match thumbnail {
                Some(thumbnail) => Some(
                    MediaThumbnail {
                        item_key: key.clone(),
                        blurhash: None,
                        thumbnail_source: Some(ViewerSource::Remote(thumbnail)),
                        fallback_source: None,
                        thumb_size: Some((400, 300)),
                    }
                    .into_element(),
                ),
                None if video_has_picture(v) => Some(
                    VideoFrame {
                        item_key: key.clone(),
                        source: v.source.clone(),
                    }
                    .into_element(),
                ),
                None => None,
            };
            let mime = file_mime(
                v.info.as_ref().and_then(|i| i.mimetype.as_deref()),
                "video/mp4",
            );
            let name = media_name(body, v.filename.as_deref(), "Video");
            let video = match picture {
                // The picture, a play mark and the badge over it.
                Some(picture) => {
                    let play_key = media::media_source_key(&v.source);
                    let (source, name, mime) = (v.source.clone(), name.clone(), mime.clone());
                    media_frame(w, h, picture)
                        .maybe_child(uploading.map(|progress| upload_overlay(w, h, progress)))
                        .on_press(move |_| {
                            if guard.allows() {
                                media::play_video(&source, name.clone(), mime.clone());
                            }
                        })
                        .child(
                            rect()
                                .position(Position::new_absolute().top(0.).left(0.))
                                .layer(1)
                                .width(Size::percent(100.))
                                .height(Size::percent(100.))
                                .center()
                                .child(
                                    rect()
                                        .center()
                                        .width(Size::px(48.))
                                        .height(Size::px(48.))
                                        .corner_radius(24.)
                                        .background((0u8, 0u8, 0u8, 120u8))
                                        .child(OpeningIcon {
                                            key: play_key,
                                            icon: freya_icons::lucide::play(),
                                            color: (255u8, 255u8, 255u8).into(),
                                            size: 24.,
                                        }),
                                ),
                        )
                        .maybe_child(badge.map(|d| {
                            rect()
                                .position(Position::new_absolute().bottom(6.).left(6.))
                                .layer(1)
                                .padding(Gaps::new(2., 8., 2., 8.))
                                .corner_radius(10.)
                                .background((0u8, 0u8, 0u8, 140u8))
                                .child(label().text(d).font_size(11.).color((255u8, 255u8, 255u8)))
                        }))
                        .into_element()
                }
                None => file_attachment(
                    freya_icons::lucide::play(),
                    name,
                    badge,
                    &v.source,
                    mime,
                    is_me,
                    guard,
                    c,
                ),
            };
            // Like an image, a picture fills the bubble; its caption keeps the padding.
            let cap = cap_view(caption(body, v.filename.as_deref()));
            if video_has_picture(v) {
                with_caption(
                    video,
                    cap.map(|cap| {
                        rect()
                            .padding(Gaps::new(0., caption_inset, 0., caption_inset))
                            .child(cap)
                            .into_element()
                    }),
                )
            } else {
                with_caption(video, cap)
            }
        }
        _ => return None,
    })
}

/// Whether a video shows a picture (its thumbnail, else a frame read from
/// the stream on Android when unencrypted) rather than a file row.
pub(super) fn video_has_picture(
    v: &matrix_sdk::ruma::events::room::message::VideoMessageEventContent,
) -> bool {
    v.info
        .as_ref()
        .is_some_and(|i| i.thumbnail_source.is_some())
        || (cfg!(target_os = "android") && matches!(v.source, MediaSource::Plain(_)))
}

/// A file's MIME type for the app opening it: the event's, else `fallback`.
fn file_mime(mimetype: Option<&str>, fallback: &str) -> String {
    mimetype
        .filter(|m| m.contains('/'))
        .unwrap_or(fallback)
        .to_string()
}

/// Clipped box an image or video thumbnail fills; the bubble rounds it.
fn media_frame(width: f32, height: f32, thumbnail: impl IntoElement) -> Rect {
    rect()
        .width(Size::px(width))
        .height(Size::px(height))
        .overflow(Overflow::Clip)
        .child(thumbnail)
}

/// Over an image or video being uploaded: dimmed, a spinner and the percentage.
fn upload_overlay(width: f32, height: f32, progress: Option<f32>) -> Rect {
    rect()
        .position(Position::new_absolute().top(0.).left(0.))
        // Above the image, which is nested deeper (layers add up).
        .layer(100)
        .width(Size::px(width))
        .height(Size::px(height))
        .center()
        .spacing(6.)
        .background((0, 0, 0, 0.35))
        .child(CircularLoader::new().size(36.))
        .maybe_child(progress.map(|p| {
            label()
                .text(format!("{}%", (p * 100.).round() as u32))
                .font_size(12.)
                .color((255u8, 255u8, 255u8))
        }))
}

/// `body` with its caption under it.
fn with_caption(body: Element, caption: Option<Element>) -> Element {
    match caption {
        None => body,
        Some(caption) => rect()
            .vertical()
            .spacing(6.)
            .child(body)
            .child(caption)
            .into_element(),
    }
}

/// A round icon, then the name over a detail (size or duration), one line
/// each; downloads on press.
#[allow(clippy::too_many_arguments)]
fn file_attachment(
    icon: Bytes,
    name: String,
    detail: Option<String>,
    source: &MediaSource,
    mime: String,
    is_me: bool,
    guard: PressGuard,
    c: AppColors,
) -> Element {
    let open_key = media::media_source_key(source);
    let source = source.clone();
    let open_name = name.clone();
    let (text, muted, icon_bg, icon_fg) = if is_me {
        (
            c.bubble_me_text,
            c.timestamp_me,
            c.bubble_me_text,
            c.bubble_me_bg,
        )
    } else {
        (
            c.bubble_other_text,
            c.on_surface_muted,
            c.primary,
            c.on_primary,
        )
    };
    rect()
        .horizontal()
        .max_width(Size::px(MEDIA_W))
        .content(Content::Flex)
        .cross_align(Alignment::Center)
        .spacing(10.)
        .on_press(move |_| {
            if guard.allows() {
                if mime.starts_with("video/") {
                    media::play_video(&source, open_name.clone(), mime.clone());
                } else {
                    media::open(&source, open_name.clone(), mime.clone());
                }
            }
        })
        .child(
            rect()
                .center()
                .width(Size::px(36.))
                .height(Size::px(36.))
                .corner_radius(18.)
                .background(icon_bg)
                .child(OpeningIcon {
                    key: open_key,
                    icon,
                    color: icon_fg.into(),
                    size: 18.,
                }),
        )
        .child(
            rect()
                .vertical()
                .width(Size::flex(1.))
                .child(
                    label()
                        .text(name)
                        .max_lines(1)
                        .text_overflow(TextOverflow::Ellipsis)
                        .font_size(14.)
                        .color(text),
                )
                .maybe_child(
                    detail.map(|d| label().text(d).max_lines(1).font_size(12.).color(muted)),
                ),
        )
        .hoverable(Size::auto(), Size::auto(), 0.)
}

#[cfg(test)]
mod tests {
    use super::media_size;

    #[test]
    fn image_frames_follow_the_aspect_ratio_within_limits() {
        assert_eq!(media_size(Some(1600), Some(900)), (240., 135.));
        assert_eq!(media_size(Some(1000), Some(1000)), (240., 240.));
        // Very tall or very wide: clamped (the image is cropped).
        assert_eq!(media_size(Some(500), Some(3000)), (240., 320.));
        assert_eq!(media_size(Some(3000), Some(300)), (240., 120.));
        assert_eq!(media_size(None, Some(10)), (240., 180.));
    }
}
