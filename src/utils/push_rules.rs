//! The account's notification settings (push rules, on the server: they
//! drive Android pushes and desktop notifications alike). Tokio side: call
//! through `on_tokio`.

use matrix_sdk::notification_settings::{
    IsEncrypted, IsOneToOne, NotificationSettings, RoomNotificationMode as Mode,
};
use matrix_sdk::ruma::push::RuleKind;

use crate::utils::matrix::CLIENT;

/// `.m.rule.master`: enabled means every notification is off.
const MASTER: &str = ".m.rule.master";
/// Mentions of me: the intentional-mentions rule, then the legacy ones (body
/// containing my name), kept in step when present.
const MENTION_RULES: [(RuleKind, &str); 3] = [
    (RuleKind::Override, ".m.rule.is_user_mention"),
    (RuleKind::Override, ".m.rule.contains_display_name"),
    (RuleKind::Content, ".m.rule.contains_user_name"),
];
const ROOM_MENTION_RULES: [(RuleKind, &str); 2] = [
    (RuleKind::Override, ".m.rule.is_room_mention"),
    (RuleKind::Override, ".m.rule.roomnotif"),
];
const INVITE_RULES: [(RuleKind, &str); 1] = [(RuleKind::Override, ".m.rule.invite_for_me")];

/// What a chat notifies for by default (rooms without their own setting).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DefaultMode {
    All,
    Mentions,
}

impl DefaultMode {
    fn of(mode: Mode) -> Self {
        match mode {
            Mode::AllMessages => Self::All,
            _ => Self::Mentions,
        }
    }

    fn mode(self) -> Mode {
        match self {
            Self::All => Mode::AllMessages,
            Self::Mentions => Mode::MentionsAndKeywordsOnly,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct PushSettings {
    pub enabled: bool,
    pub direct: DefaultMode,
    pub groups: DefaultMode,
    pub mentions: bool,
    pub room_mentions: bool,
    pub invites: bool,
    pub keywords: Vec<String>,
}

/// A setting to change.
#[derive(Clone, Debug)]
pub enum Change {
    Enabled(bool),
    Direct(DefaultMode),
    Groups(DefaultMode),
    Mentions(bool),
    RoomMentions(bool),
    Invites(bool),
    AddKeyword(String),
    RemoveKeyword(String),
}

async fn settings() -> Option<NotificationSettings> {
    Some(CLIENT.get()?.notification_settings().await)
}

/// Whether any of `rules` is on; `default` when none exists on this server.
async fn any_enabled(s: &NotificationSettings, rules: &[(RuleKind, &str)], default: bool) -> bool {
    let mut found = false;
    for (kind, id) in rules {
        match s.is_push_rule_enabled(kind.clone(), *id).await {
            Ok(true) => return true,
            Ok(false) => found = true,
            Err(_) => {}
        }
    }
    if found { false } else { default }
}

pub async fn load() -> Option<PushSettings> {
    let s = settings().await?;
    let mode = |one_to_one| {
        let s = &s;
        async move {
            DefaultMode::of(
                s.get_default_room_notification_mode(IsEncrypted::Yes, one_to_one)
                    .await,
            )
        }
    };
    let mut keywords: Vec<String> = s.enabled_keywords().await.into_iter().collect();
    keywords.sort_by_key(|k| k.to_lowercase());
    Some(PushSettings {
        enabled: !s
            .is_push_rule_enabled(RuleKind::Override, MASTER)
            .await
            .unwrap_or(false),
        direct: mode(IsOneToOne::Yes).await,
        groups: mode(IsOneToOne::No).await,
        mentions: any_enabled(&s, &MENTION_RULES, true).await,
        room_mentions: any_enabled(&s, &ROOM_MENTION_RULES, true).await,
        invites: any_enabled(&s, &INVITE_RULES, true).await,
        keywords,
    })
}

/// Sets every rule of `rules` the server has; fails only if none could be set.
async fn set_rules(
    s: &NotificationSettings,
    rules: &[(RuleKind, &str)],
    on: bool,
) -> Result<(), String> {
    let mut last_error = None;
    let mut any = false;
    for (kind, id) in rules {
        match s.set_push_rule_enabled(kind.clone(), *id, on).await {
            Ok(()) => any = true,
            Err(e) => last_error = Some(e.to_string()),
        }
    }
    match (any, last_error) {
        (false, Some(e)) => Err(e),
        _ => Ok(()),
    }
}

fn fail(e: impl std::fmt::Display) -> String {
    tracing::warn!("notification settings: {e}");
    "Couldn't save the notification setting".to_string()
}

/// Applies `change` on the server. Errors are for the user.
pub async fn apply(change: Change) -> Result<(), String> {
    let s = settings().await.ok_or("Not signed in")?;
    match change {
        Change::Enabled(on) => s
            .set_push_rule_enabled(RuleKind::Override, MASTER, !on)
            .await
            .map_err(fail)?,
        Change::Direct(mode) | Change::Groups(mode) => {
            let one_to_one = if matches!(change, Change::Direct(_)) {
                IsOneToOne::Yes
            } else {
                IsOneToOne::No
            };
            for encrypted in [IsEncrypted::Yes, IsEncrypted::No] {
                s.set_default_room_notification_mode(encrypted, one_to_one, mode.mode())
                    .await
                    .map_err(fail)?;
            }
        }
        Change::Mentions(on) => set_rules(&s, &MENTION_RULES, on).await.map_err(fail)?,
        Change::RoomMentions(on) => set_rules(&s, &ROOM_MENTION_RULES, on).await.map_err(fail)?,
        Change::Invites(on) => set_rules(&s, &INVITE_RULES, on).await.map_err(fail)?,
        Change::AddKeyword(keyword) => {
            let keyword = keyword.trim().to_string();
            if keyword.is_empty() {
                return Ok(());
            }
            s.add_keyword(keyword).await.map_err(fail)?
        }
        Change::RemoveKeyword(keyword) => s.remove_keyword(&keyword).await.map_err(fail)?,
    }
    Ok(())
}
