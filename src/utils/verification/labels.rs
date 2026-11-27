//! What the verification sheet says: names and cancellation reasons.

use matrix_sdk::ruma::events::key::verification::cancel::CancelCode;

/// Who we verify with, while the other session isn't known yet.
pub const OTHER_SESSIONS: &str = "your other session";
/// `Done { with }` when this session got verified.
pub const THIS_SESSION: &str = "This session";

/// A session: its display name, else its ID.
pub fn device_label(display_name: Option<&str>, device_id: &str) -> String {
    match display_name.map(str::trim) {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => device_id.to_string(),
    }
}

/// A user: their display name, else their user ID's localpart.
pub fn user_label(display_name: Option<&str>, user_id: &str) -> String {
    match display_name.map(str::trim) {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => user_id
            .strip_prefix('@')
            .and_then(|id| id.split(':').next())
            .unwrap_or(user_id)
            .to_string(),
    }
}

/// Why a verification stopped, for the user. `own`: with one of our sessions.
pub fn cancel_reason(code: &CancelCode, by_us: bool, own: bool) -> String {
    let other = if own {
        "The other session"
    } else {
        "The other side"
    };
    match code {
        CancelCode::User if by_us => "You cancelled".to_string(),
        CancelCode::User => format!("{other} cancelled"),
        CancelCode::Timeout => "Timed out".to_string(),
        CancelCode::MismatchedSas | CancelCode::MismatchedCommitment | CancelCode::KeyMismatch => {
            "The emojis didn't match".to_string()
        }
        CancelCode::Accepted => "Answered on another of your sessions".to_string(),
        CancelCode::UnknownMethod => format!("{other} can't verify with emojis"),
        _ => "Verification failed".to_string(),
    }
}

/// The 7 SAS emojis as two rows: 4 then 3.
pub fn emoji_rows<T>(emojis: &[T]) -> (&[T], &[T]) {
    emojis.split_at(emojis.len().min(4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_fall_back_to_ids() {
        assert_eq!(device_label(Some("Pixel 8"), "ABCD"), "Pixel 8");
        assert_eq!(device_label(Some("  "), "ABCD"), "ABCD");
        assert_eq!(device_label(None, "ABCD"), "ABCD");
        assert_eq!(user_label(Some("Alice"), "@alice:example.org"), "Alice");
        assert_eq!(user_label(None, "@alice:example.org"), "alice");
    }

    #[test]
    fn reasons() {
        assert_eq!(
            cancel_reason(&CancelCode::User, false, true),
            "The other session cancelled"
        );
        assert_eq!(
            cancel_reason(&CancelCode::User, false, false),
            "The other side cancelled"
        );
        assert_eq!(
            cancel_reason(&CancelCode::Timeout, false, true),
            "Timed out"
        );
        assert_eq!(
            cancel_reason(&CancelCode::MismatchedSas, true, false),
            "The emojis didn't match"
        );
    }

    #[test]
    fn emoji_grid_is_four_then_three() {
        let emojis = [1, 2, 3, 4, 5, 6, 7];
        let (top, bottom) = emoji_rows(&emojis);
        assert_eq!(top, &[1, 2, 3, 4]);
        assert_eq!(bottom, &[5, 6, 7]);
        let (top, bottom) = emoji_rows(&emojis[..2]);
        assert_eq!((top.len(), bottom.len()), (2, 0));
    }
}
