//! Date and time labels, in local time.

use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone, Utc};
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;

fn local(ts: MilliSecondsSinceUnixEpoch) -> Option<DateTime<Local>> {
    let millis = u64::from(ts.get()) as i64;
    Utc.timestamp_millis_opt(millis).single().map(Into::into)
}

/// [`format_timestamp`] of a time in ms since the Unix epoch.
pub fn format_ms(ms: u64) -> String {
    format_timestamp(MilliSecondsSinceUnixEpoch(
        matrix_sdk::ruma::UInt::try_from(ms).unwrap_or_default(),
    ))
}

/// Time of day, e.g. "14:05": a message's time under a day divider.
pub fn format_time_of_day(ts: MilliSecondsSinceUnixEpoch) -> String {
    local(ts)
        .map(|dt| dt.format("%H:%M").to_string())
        .unwrap_or_default()
}

pub fn format_timestamp(ts: MilliSecondsSinceUnixEpoch) -> String {
    let Some(dt_local) = local(ts) else {
        return String::new();
    };
    let now = Local::now();
    let age = now.signed_duration_since(dt_local);

    if age.num_seconds() < 3600 {
        format!("{}m", age.num_minutes().max(0))
    } else if age.num_hours() < 24 {
        dt_local.format("%H:%M").to_string()
    } else if age.num_days() < 7 {
        dt_local.format("%a").to_string()
    } else if dt_local.year() == now.year() {
        dt_local.format("%b %-d").to_string()
    } else {
        dt_local.format("%b %-d, %Y").to_string()
    }
}

/// Full local date and time, e.g. "Monday 28 September 2026, 14:05" (tooltips).
pub fn format_full_timestamp(ts: MilliSecondsSinceUnixEpoch) -> String {
    let Some(dt_local) = local(ts) else {
        return String::new();
    };
    dt_local.format("%A %-d %B %Y, %H:%M").to_string()
}

/// Returns a sortable "YYYY-MM-DD" string for the given timestamp (local time).
pub fn format_date_key(ts: MilliSecondsSinceUnixEpoch) -> String {
    local(ts).map_or_else(String::new, |dt| dt.format("%Y-%m-%d").to_string())
}

/// Returns a human-readable date label for display as a date separator.
pub fn format_date_label(date_key: &str) -> String {
    let today = Local::now().date_naive();
    let yesterday = today.pred_opt().unwrap_or(today);

    if let Ok(date) = NaiveDate::parse_from_str(date_key, "%Y-%m-%d") {
        if date == today {
            return "Today".to_string();
        } else if date == yesterday {
            return "Yesterday".to_string();
        } else if today.signed_duration_since(date).num_days() < 7 {
            // Within the last week: show weekday name
            let dt = date.and_hms_opt(12, 0, 0).unwrap_or_default();
            if let Some(local_dt) = Local.from_local_datetime(&dt).single() {
                return local_dt.format("%A").to_string();
            }
        } else {
            let dt = date.and_hms_opt(12, 0, 0).unwrap_or_default();
            if let Some(local_dt) = Local.from_local_datetime(&dt).single() {
                return local_dt.format("%B %-d, %Y").to_string();
            }
        }
    }
    date_key.to_string()
}

/// How long ago `ms` was, from `now_ms`: "just now", "5 min ago", "3 h ago",
/// "yesterday", "12 days ago", then "on Mar 3" ("on Mar 3, 2024" in another year).
pub fn format_ago(ms: u64, now_ms: u64) -> String {
    let secs = now_ms.saturating_sub(ms) / 1000;
    let (mins, hours, days) = (secs / 60, secs / 3600, secs / 86_400);
    if mins < 1 {
        "just now".into()
    } else if hours < 1 {
        format!("{mins} min ago")
    } else if days < 1 {
        format!("{hours} h ago")
    } else if days < 2 {
        "yesterday".into()
    } else if days < 30 {
        format!("{days} days ago")
    } else {
        let to_local = |ms: u64| {
            Utc.timestamp_millis_opt(ms as i64)
                .single()
                .map(DateTime::<Local>::from)
        };
        match (to_local(ms), to_local(now_ms)) {
            (Some(then), Some(now)) if then.year() == now.year() => {
                then.format("on %b %-d").to_string()
            }
            (Some(then), _) => then.format("on %b %-d, %Y").to_string(),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::format_ago;

    const MIN: u64 = 60_000;
    const DAY: u64 = 24 * 60 * MIN;

    #[test]
    fn ago_labels() {
        let now = 1_800_000_000_000;
        assert_eq!(format_ago(now - 10_000, now), "just now");
        assert_eq!(format_ago(now + 5_000, now), "just now");
        assert_eq!(format_ago(now - 5 * MIN, now), "5 min ago");
        assert_eq!(format_ago(now - 3 * 60 * MIN, now), "3 h ago");
        assert_eq!(format_ago(now - DAY - MIN, now), "yesterday");
        assert_eq!(format_ago(now - 12 * DAY, now), "12 days ago");
        assert!(format_ago(now - 400 * DAY, now).starts_with("on "));
    }
}
