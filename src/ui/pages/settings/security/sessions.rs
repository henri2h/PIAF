use freya::prelude::*;
use freya_icons::lucide;

use super::section;
use crate::ui::components::ListItem;
use crate::utils::const_values::AppColors;
use crate::utils::recovery::Session;
use crate::utils::time::format_ago;

/// No activity for this long: the session is marked inactive.
const INACTIVE_MS: u64 = 90 * 24 * 3600 * 1000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum SessionKind {
    Mobile,
    Web,
    Desktop,
}

/// Guessed from the client's name, e.g. "Element X Android",
/// "app.element.io: Firefox on Linux", "PIAF Desktop".
pub(super) fn session_kind(name: &str) -> SessionKind {
    let name = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    // Platforms, then phone brands and models ("PIAF on Pixel 10a").
    if has(&[
        "android",
        "ios",
        "iphone",
        "ipad",
        "mobile",
        "phone",
        "pixel",
        "galaxy",
        "fairphone",
        "oneplus",
        "xiaomi",
        "redmi",
        "poco",
        "xperia",
        "moto",
        "huawei",
        "honor",
        "oppo",
        "vivo",
        "nokia",
    ]) {
        SessionKind::Mobile
    } else if has(&[
        "web",
        "firefox",
        "chrome",
        "chromium",
        "safari",
        "edge",
        "opera",
        "browser",
        "element.io",
    ]) {
        SessionKind::Web
    } else {
        SessionKind::Desktop
    }
}

pub(super) fn session_icon(name: &str) -> bytes::Bytes {
    match session_kind(name) {
        SessionKind::Mobile => lucide::smartphone(),
        SessionKind::Web => lucide::globe(),
        SessionKind::Desktop => lucide::monitor(),
    }
}

pub(super) fn is_inactive(session: &Session, now_ms: u64) -> bool {
    session
        .last_seen_ms
        .is_some_and(|ts| now_ms.saturating_sub(ts) > INACTIVE_MS)
}

/// "Active 5 min ago", "Inactive for 90+ days", "Active now" (this one).
pub(super) fn activity_label(session: &Session, now_ms: u64) -> String {
    if session.current {
        return "Active now".into();
    }
    match session.last_seen_ms {
        _ if is_inactive(session, now_ms) => "Inactive for 90+ days".into(),
        Some(ts) => format!("Active {}", format_ago(ts, now_ms)),
        None => "No recent activity".into(),
    }
}

/// "Verified" (filled) / "Not verified" (outlined).
pub(super) fn verified_badge(verified: bool, c: AppColors) -> Rect {
    let (text, fg, bg) = if verified {
        ("Verified", c.on_primary_container, c.primary_container)
    } else {
        (
            "Not verified",
            c.on_surface_variant,
            c.surface_container_high,
        )
    };
    rect()
        .padding(Gaps::new(2., 8., 2., 8.))
        .corner_radius(8.)
        .background(bg)
        .child(label().text(text).font_size(11.).color(fg))
}

pub(super) fn session_row(
    session: &Session,
    now_ms: u64,
    c: AppColors,
    on_press: impl FnMut(()) + 'static,
) -> Element {
    let inactive = is_inactive(session, now_ms);
    rect()
        .key(&session.id)
        .child(
            ListItem::new(session.name.clone())
                .leading(
                    rect()
                        .width(Size::px(40.))
                        .height(Size::px(40.))
                        .corner_radius(20.)
                        .center()
                        .background(c.surface_container_high)
                        .child(
                            SvgViewer::new(if inactive {
                                lucide::clock_alert()
                            } else {
                                session_icon(&session.name)
                            })
                            .color(c.on_surface_variant)
                            .width(Size::px(20.))
                            .height(Size::px(20.)),
                        ),
                )
                .badge(verified_badge(session.verified, c))
                .supporting(activity_label(session, now_ms))
                .chevron()
                .on_press(on_press),
        )
        .into_element()
}

/// "This session", "Other sessions" and the sign-out rows. `on_sign_out`
/// gets the sessions and whether they are the inactive ones.
pub(super) fn sessions_section(
    sessions: &[Session],
    c: AppColors,
    on_open: EventHandler<String>,
    on_sign_out: EventHandler<(Vec<String>, bool)>,
) -> Vec<Element> {
    let now = crate::utils::now_ms();
    let mut out = Vec::new();
    let (current, others): (Vec<&Session>, Vec<&Session>) =
        sessions.iter().partition(|s| s.current);
    let row = |s: &Session| {
        let on_open = on_open.clone();
        let id = s.id.clone();
        session_row(s, now, c, move |_| on_open.call(id.clone()))
    };
    out.push(section("This session", c));
    out.extend(current.into_iter().map(row));
    if !others.is_empty() {
        out.push(section(&format!("Other sessions ({})", others.len()), c));
        let inactive: Vec<String> = others
            .iter()
            .filter(|s| is_inactive(s, now))
            .map(|s| s.id.clone())
            .collect();
        let all: Vec<String> = others.iter().map(|s| s.id.clone()).collect();
        out.extend(others.into_iter().map(row));
        // When every other session is inactive, its row alone covers them.
        let some_active = inactive.len() < all.len();
        if !inactive.is_empty() {
            let on_sign_out = on_sign_out.clone();
            out.push(
                ListItem::new(format!(
                    "Sign out of inactive sessions ({})",
                    inactive.len()
                ))
                .icon(lucide::clock_alert(), c.error)
                .supporting("Not used for 90 days or more")
                .destructive()
                .on_press(move |_| on_sign_out.call((inactive.clone(), true)))
                .into_element(),
            );
        }
        if some_active {
            out.push(
                ListItem::new("Sign out of all other sessions")
                    .icon(lucide::log_out(), c.error)
                    .destructive()
                    .on_press(move |_| on_sign_out.call((all.clone(), false)))
                    .into_element(),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 3600 * 1000;

    #[test]
    fn icon_from_client_name() {
        assert_eq!(session_kind("Element X Android"), SessionKind::Mobile);
        assert_eq!(session_kind("Element iOS"), SessionKind::Mobile);
        assert_eq!(session_kind("PIAF on Pixel (Android)"), SessionKind::Mobile);
        assert_eq!(session_kind("PIAF on Pixel 10a"), SessionKind::Mobile);
        assert_eq!(session_kind("PIAF on Fairphone 6"), SessionKind::Mobile);
        assert_eq!(
            session_kind("PIAF on Linux (TUX-NEON)"),
            SessionKind::Desktop
        );
        assert_eq!(
            session_kind("app.element.io: Firefox on Linux"),
            SessionKind::Web
        );
        assert_eq!(session_kind("Element Web"), SessionKind::Web);
        assert_eq!(session_kind("Element Desktop: Linux"), SessionKind::Desktop);
        assert_eq!(session_kind("ABCDEFGHIJ"), SessionKind::Desktop);
    }

    fn session(current: bool, last_seen_ms: Option<u64>) -> Session {
        Session {
            id: "DEV".into(),
            name: "Phone".into(),
            verified: false,
            current,
            last_seen_ms,
        }
    }

    #[test]
    fn activity_labels() {
        let now = 1_800_000_000_000;
        assert_eq!(activity_label(&session(true, None), now), "Active now");
        assert_eq!(
            activity_label(&session(false, Some(now - 5 * 60_000)), now),
            "Active 5 min ago"
        );
        assert_eq!(
            activity_label(&session(false, Some(now - 3 * DAY)), now),
            "Active 3 days ago"
        );
        let old = session(false, Some(now - 120 * DAY));
        assert!(is_inactive(&old, now));
        assert_eq!(activity_label(&old, now), "Inactive for 90+ days");
        assert_eq!(
            activity_label(&session(false, None), now),
            "No recent activity"
        );
    }
}
