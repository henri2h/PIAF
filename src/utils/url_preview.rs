//! Link previews: the homeserver fetches the page and returns its OpenGraph data.

use std::sync::atomic::{AtomicBool, Ordering};

use freya_query::prelude::QueryCapability;
use matrix_sdk::ruma::OwnedMxcUri;
use matrix_sdk::ruma::exports::serde_json::{self, Value};

use crate::utils::links::{self, Piece};
use crate::utils::matrix::{CLIENT, DATA_DIR};
use crate::utils::on_tokio;

/// The first `http(s)` URL written in `text`.
pub fn first_url(text: &str) -> Option<&str> {
    links::pieces(text).into_iter().find_map(|p| match p {
        Piece::Url(url) => Some(url),
        Piece::Text(_) => None,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct UrlPreview {
    pub title: Option<String>,
    pub description: Option<String>,
    pub site_name: Option<String>,
    pub image: Option<OwnedMxcUri>,
}

fn text(data: &Value, key: &str) -> Option<String> {
    let s = data.get(key)?.as_str()?.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

/// The OpenGraph fields of the server's answer; `None` when there is nothing
/// worth a card (no title and no description).
pub fn parse(json: &str) -> Option<UrlPreview> {
    let data: Value = serde_json::from_str(json).ok()?;
    let title = text(&data, "og:title");
    let description = text(&data, "og:description");
    if title.is_none() && description.is_none() {
        return None;
    }
    let image = text(&data, "og:image")
        .map(OwnedMxcUri::from)
        .filter(|uri| uri.is_valid());
    Some(UrlPreview {
        title,
        description,
        site_name: text(&data, "og:site_name"),
        image,
    })
}

/// Preview of a URL, keyed by it. Failures are cached like answers.
#[derive(Clone, PartialEq, Hash, Eq)]
pub struct FetchUrlPreview;

impl QueryCapability for FetchUrlPreview {
    type Ok = Option<UrlPreview>;
    type Err = ();
    type Keys = String;

    async fn run(&self, url: &String) -> Result<Option<UrlPreview>, ()> {
        let url = url.clone();
        on_tokio(async move {
            let client = CLIENT.get().ok_or(())?;
            let data = client
                .media()
                .get_media_preview(&url, None)
                .await
                .map_err(|e| tracing::debug!(target: "piaf::preview", "preview failed: {e}"))?;
            Ok(data.and_then(|raw| parse(raw.get())))
        })
        .await
        .ok_or(())?
    }
}

// Preference (default on), a file next to the theme's.

static ENABLED: AtomicBool = AtomicBool::new(true);

fn pref_file() -> Option<std::path::PathBuf> {
    DATA_DIR
        .get()
        .and_then(|d| d.parent())
        .map(|p| p.join("link_previews_pref"))
}

/// Reads the saved preference; called once at startup of the settings or first use.
pub fn enabled() -> bool {
    static LOADED: std::sync::Once = std::sync::Once::new();
    LOADED.call_once(|| {
        let off = pref_file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .is_some_and(|s| s.trim() == "0");
        ENABLED.store(!off, Ordering::Relaxed);
    });
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    enabled();
    ENABLED.store(on, Ordering::Relaxed);
    if let Some(path) = pref_file() {
        tokio::spawn(async move {
            let _ = tokio::fs::write(&path, if on { "1" } else { "0" }).await;
        });
    }
}

/// The URL to preview in a message of `room_id`: none in encrypted rooms (the
/// homeserver would see the link) or when previews are off.
pub fn url_to_preview<'a>(room_id: &str, body: &'a str) -> Option<&'a str> {
    let url = first_url(body)?;
    if !enabled() {
        return None;
    }
    let room = crate::utils::matrix::get_room(room_id)?;
    (!room.encryption_state().is_encrypted()).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_url_skips_text_and_trims() {
        assert_eq!(
            first_url("look (https://a.org/x). and http://b.org"),
            Some("https://a.org/x")
        );
        assert_eq!(first_url("no link here"), None);
    }

    #[test]
    fn parses_open_graph() {
        let p = parse(
            r#"{"og:title":" Title ","og:description":"Desc","og:site_name":"Site",
                "og:image":"mxc://example.org/abc","matrix:image:size":123}"#,
        )
        .unwrap();
        assert_eq!(p.title.as_deref(), Some("Title"));
        assert_eq!(p.description.as_deref(), Some("Desc"));
        assert_eq!(p.site_name.as_deref(), Some("Site"));
        assert_eq!(p.image.unwrap().as_str(), "mxc://example.org/abc");
    }

    #[test]
    fn rejects_empty_or_bad_data() {
        assert!(parse("{}").is_none());
        assert!(parse(r#"{"og:image":"mxc://a/b"}"#).is_none());
        assert!(parse("not json").is_none());
        let p = parse(r#"{"og:title":"T","og:image":"https://x/y.png"}"#).unwrap();
        assert!(p.image.is_none());
    }
}
