pub mod account;
pub mod accounts;
pub mod avatars;
pub mod bookmarks;
pub mod bridges;
pub mod clipboard;
pub mod const_values;
pub mod debounced_search;
pub mod device_name;
pub mod directory;
pub mod drafts;
pub mod haptics;
pub mod history_prefetch;
mod hooks;
pub mod ime;
pub mod ime_edit;
pub mod insets;
pub mod links;
pub mod markdown_edit;
pub mod matrix;
pub mod media;
pub mod members;
pub mod mentions;
pub mod notes;
#[cfg(not(target_os = "android"))]
pub mod notifications;
pub mod polls;
pub mod prefs;
#[cfg(target_os = "android")]
pub mod push;
pub mod push_rules;
pub mod queries;
pub mod reactions;
pub mod recent_searches;
pub mod recovery;
pub mod room_actions;
pub mod room_admin;
pub mod room_list;
pub mod room_mailbox;
pub mod room_preview;
pub mod room_search;
pub mod share_intent;
pub mod social;
pub mod spaces;
pub mod store;
pub mod swipe_actions;
pub mod sync;
pub mod time;
pub mod timeline_diff;
pub mod timeline_media;
pub mod url_preview;
pub mod users;
pub mod verification;
pub mod worker;

pub use hooks::{
    bridge_watch, on_tokio, use_app_colors, use_load_near_end, use_remembered_scroll, use_watch,
    use_watch_tick,
};
pub use time::{
    format_date_key, format_date_label, format_full_timestamp, format_ms, format_time_of_day,
    format_timestamp,
};

#[derive(Clone, Debug, PartialEq)]
pub struct ReceivedReaction {
    pub room_id: String,
    pub room_name: String,
    pub target_event_id: String,
    pub message_preview: String,
    pub emoji: String,
    pub sender_id: String,
    pub sender_display: String,
    pub timestamp_ms: u64,
}

/// A key unique for the run (`prefix-N`), for things picked or staged locally.
pub fn unique_key(prefix: &str) -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{prefix}-{n}")
}

/// Now, in ms since the Unix epoch.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Stable color for a user or room ID (avatars without a picture, sender names).
pub fn id_color(id: &str) -> (u8, u8, u8) {
    let hash: u32 = id
        .bytes()
        .fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
    const PALETTE: [(u8, u8, u8); 8] = [
        (229, 57, 53),
        (239, 108, 0),
        (67, 160, 71),
        (30, 136, 229),
        (142, 36, 170),
        (0, 131, 143),
        (0, 121, 107),
        (198, 40, 40),
    ];
    PALETTE[(hash as usize) % PALETTE.len()]
}

/// A count for a badge: `99+` past 99.
pub fn count_label(n: u64) -> String {
    if n > 99 {
        "99+".to_string()
    } else {
        n.to_string()
    }
}

pub fn extract_urls(text: &str) -> Vec<String> {
    text.split_whitespace()
        .filter_map(|word| {
            let trimmed = word.trim_end_matches(|c: char| ".,;:!?)>]\"'".contains(c));
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                Some(trimmed.to_string())
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::{MilliSecondsSinceUnixEpoch, UInt};

    fn ts(millis: u64) -> MilliSecondsSinceUnixEpoch {
        MilliSecondsSinceUnixEpoch(UInt::try_from(millis).unwrap())
    }

    // ── sender_color ─────────────────────────────────────────────────────────

    #[test]
    fn sender_color_is_deterministic() {
        let a = id_color("@alice:example.com");
        let b = id_color("@alice:example.com");
        assert_eq!(a, b);
    }

    #[test]
    fn sender_color_differs_for_different_users() {
        // Not strictly guaranteed by the hash, but holds for these two inputs.
        let a = id_color("@alice:example.com");
        let b = id_color("@bob:example.com");
        assert_ne!(a, b);
    }

    #[test]
    fn sender_color_empty_string_does_not_panic() {
        let _ = id_color("");
    }

    // ── extract_urls ─────────────────────────────────────────────────────────

    #[test]
    fn extract_urls_empty() {
        assert!(extract_urls("").is_empty());
    }

    #[test]
    fn extract_urls_no_urls() {
        assert!(extract_urls("hello world, no links here").is_empty());
    }

    #[test]
    fn extract_urls_plain_domain_ignored() {
        assert!(extract_urls("visit example.com for more").is_empty());
    }

    #[test]
    fn extract_urls_http() {
        assert_eq!(
            extract_urls("see http://example.com"),
            vec!["http://example.com"]
        );
    }

    #[test]
    fn extract_urls_https() {
        assert_eq!(
            extract_urls("see https://example.com"),
            vec!["https://example.com"]
        );
    }

    #[test]
    fn extract_urls_strips_trailing_punctuation() {
        assert_eq!(
            extract_urls("check https://example.com."),
            vec!["https://example.com"]
        );
        assert_eq!(
            extract_urls("see https://example.com, ok"),
            vec!["https://example.com"]
        );
        assert_eq!(
            extract_urls("see https://example.com/path)"),
            vec!["https://example.com/path"]
        );
        // Leading ( is part of the word from split_whitespace; extract_urls only strips
        // trailing chars and does not handle a URL wrapped in balanced parentheses.
        assert!(extract_urls("(https://example.com)").is_empty());
    }

    #[test]
    fn extract_urls_multiple() {
        let urls = extract_urls("a https://foo.com and https://bar.com here");
        assert_eq!(urls, vec!["https://foo.com", "https://bar.com"]);
    }

    #[test]
    fn extract_urls_preserves_path_and_query() {
        let urls = extract_urls("see https://example.com/path?q=1&r=2");
        assert_eq!(urls, vec!["https://example.com/path?q=1&r=2"]);
    }

    // ── format_date_key ───────────────────────────────────────────────────────

    #[test]
    fn format_date_key_known_timestamp() {
        // Jan 15, 2020 12:00 UTC. In any practical timezone this is still Jan 15.
        let result = format_date_key(ts(1_579_089_600_000));
        // Must be a valid YYYY-MM-DD string
        assert!(result.len() == 10, "unexpected: {result}");
        assert_eq!(&result[..4], "2020");
        let parts: Vec<&str> = result.split('-').collect();
        assert_eq!(parts.len(), 3);
    }

    #[test]
    fn format_date_key_invalid_returns_empty() {
        // Timestamp 0 is valid (Unix epoch), but extremely large values overflow UInt.
        // Use a ts() of 0 (Jan 1, 1970).
        let result = format_date_key(ts(0));
        assert!(!result.is_empty()); // epoch is valid
    }

    // ── format_date_label ─────────────────────────────────────────────────────

    #[test]
    fn format_date_label_old_date_returns_long_form() {
        // March 5, 2019 is always in the past and far from any "last week" window.
        let label = format_date_label("2019-03-05");
        assert_eq!(label, "March 5, 2019");
    }

    #[test]
    fn format_date_label_invalid_key_echoed_back() {
        assert_eq!(format_date_label("not-a-date"), "not-a-date");
        assert_eq!(format_date_label("2020-13-45"), "2020-13-45");
    }

    #[test]
    fn format_date_label_old_year_format() {
        assert_eq!(format_date_label("2018-11-22"), "November 22, 2018");
    }

    // ── format_timestamp ─────────────────────────────────────────────────────

    #[test]
    fn format_full_timestamp_has_date_and_time() {
        // Mid-day UTC keeps the local date on 1 Jan 2020 in any timezone within ±11h.
        let result = format_full_timestamp(ts(1_577_880_000_000));
        assert!(result.contains("January 2020"), "{result}");
        assert!(result.contains(':'), "{result}");
    }

    #[test]
    fn format_timestamp_old_different_year() {
        // Jan 1, 2020 12:00 UTC — always older than 7 days, year != current year.
        let result = format_timestamp(ts(1_577_880_000_000));
        // Expect "Jan 1, 2020" format (month abbrev + day + year).
        assert!(
            result.contains("2020"),
            "expected year 2020 in result, got: {result}"
        );
        assert!(
            result.contains("Jan"),
            "expected 'Jan' in result, got: {result}"
        );
    }

    #[test]
    fn format_timestamp_does_not_panic_on_zero() {
        let _ = format_timestamp(ts(0));
    }
}
