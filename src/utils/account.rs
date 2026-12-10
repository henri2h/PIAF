//! Account management for the active client (tokio side, call through
//! `on_tokio`): password, email addresses and phone numbers, deactivation,
//! ignored users, the local cache. Server password challenges go through
//! [`recovery::with_password`] like the security settings'.

use std::sync::OnceLock;

use matrix_sdk::Client;
use matrix_sdk::media::MediaRetentionPolicy;
use matrix_sdk::ruma::events::ignored_user_list::IgnoredUserListEventContent;
use matrix_sdk::ruma::thirdparty::Medium;
use matrix_sdk::ruma::{ClientSecret, OwnedClientSecret, OwnedSessionId, UserId, uint};
use rand::{RngExt, rng};
use tokio::sync::watch;

use super::matrix::CLIENT;
use super::recovery::{Failure, Uia, sdk_failure, with_password};

fn client() -> Result<Client, Failure> {
    CLIENT
        .get()
        .cloned()
        .ok_or_else(|| Failure::Other("not signed in".into()))
}

/// Bumped when the ignored users change (from here).
pub fn changes() -> watch::Receiver<u64> {
    changes_tx().subscribe()
}

fn changes_tx() -> &'static watch::Sender<u64> {
    static TX: OnceLock<watch::Sender<u64>> = OnceLock::new();
    TX.get_or_init(|| watch::channel(0).0)
}

fn bump() {
    changes_tx().send_modify(|n| *n += 1);
}

// ---------------------------------------------------------------------------
// Password and deactivation
// ---------------------------------------------------------------------------

/// The server's minimum is unknown; this only catches typos of nothing.
pub const MIN_PASSWORD_CHARS: usize = 8;

/// Checks a new password and its confirmation.
pub fn check_new_password(new: &str, confirm: &str) -> Result<(), String> {
    if new.chars().count() < MIN_PASSWORD_CHARS {
        return Err(format!("Use at least {MIN_PASSWORD_CHARS} characters"));
    }
    if new != confirm {
        return Err("The passwords don't match".into());
    }
    Ok(())
}

/// Changes the account password; `current` answers the server's challenge.
/// Other sessions stay signed in (the server may sign them out).
pub async fn change_password(current: String, new: String) -> Result<(), Failure> {
    let client = client()?;
    let c = client.clone();
    with_password(&client, Some(&current), move |auth| {
        let (c, new) = (c.clone(), new.clone());
        async move {
            c.account()
                .change_password(&new, auth)
                .await
                .map(|_| ())
                .map_err(Uia::sdk)
        }
    })
    .await
    .map_err(|e| match e {
        Failure::NeedsPassword => Failure::WrongPassword,
        other => other,
    })
}

/// Deactivates the account for good (`erase`: ask the server to forget what
/// was sent), then removes it from this device. The caller restarts.
pub async fn deactivate(password: String, erase: bool) -> Result<(), Failure> {
    let client = client()?;
    let c = client.clone();
    with_password(&client, Some(&password), move |auth| {
        let c = c.clone();
        async move {
            c.account()
                .deactivate(None, auth, erase)
                .await
                .map(|_| ())
                .map_err(Uia::sdk)
        }
    })
    .await?;
    tracing::info!("account deactivated");
    crate::utils::sync::stop().await;
    if let Some((id, _)) = crate::utils::matrix::ACCOUNT.get() {
        crate::utils::accounts::remove(id).await;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Email addresses and phone numbers
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug)]
pub struct ThreePid {
    pub address: String,
    pub is_email: bool,
}

pub async fn threepids() -> Result<Vec<ThreePid>, Failure> {
    let client = client()?;
    let list = client
        .account()
        .get_3pids()
        .await
        .map_err(|e| sdk_failure(&e))?
        .threepids;
    Ok(list
        .into_iter()
        .map(|t| ThreePid {
            is_email: t.medium == Medium::Email,
            address: t.address,
        })
        .collect())
}

pub async fn remove_threepid(threepid: ThreePid) -> Result<(), Failure> {
    let medium = if threepid.is_email {
        Medium::Email
    } else {
        Medium::Msisdn
    };
    client()?
        .account()
        .delete_3pid(&threepid.address, medium, None)
        .await
        .map(|_| ())
        .map_err(|e| sdk_failure(&e))
}

/// An email address waiting for the link sent to it to be opened.
#[derive(Clone, PartialEq, Debug)]
pub struct PendingEmail {
    pub email: String,
    secret: OwnedClientSecret,
    sid: OwnedSessionId,
}

/// Asks the server to send a validation link to `email`.
pub async fn request_email(email: String) -> Result<PendingEmail, Failure> {
    let email = email.trim().to_string();
    if !email.contains('@') {
        return Err(Failure::Other("enter an email address".into()));
    }
    let bytes: [u8; 16] = rng().random();
    let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let secret: OwnedClientSecret = ClientSecret::parse(&secret)
        .map_err(|e| Failure::Other(e.to_string()))?
        .to_owned();
    let response = client()?
        .account()
        .request_3pid_email_token(&secret, &email, uint!(1))
        .await
        .map_err(|e| sdk_failure(&e))?;
    Ok(PendingEmail {
        email,
        secret,
        sid: response.sid,
    })
}

/// Adds the address once its link was opened (`password` when asked).
pub async fn finish_email(pending: PendingEmail, password: Option<String>) -> Result<(), Failure> {
    let client = client()?;
    let c = client.clone();
    with_password(&client, password.as_deref(), move |auth| {
        let (c, pending) = (c.clone(), pending.clone());
        async move {
            c.account()
                .add_3pid(&pending.secret, &pending.sid, auth)
                .await
                .map(|_| ())
                .map_err(|e| {
                    // Not validated yet: the link wasn't opened.
                    if e.as_client_api_error().is_some_and(|api| {
                        matches!(
                            api.error_kind(),
                            Some(matrix_sdk::ruma::api::error::ErrorKind::ThreepidAuthFailed)
                        )
                    }) {
                        Uia {
                            challenge: None,
                            failure: Failure::Other(
                                "the address isn't confirmed yet: open the link in the email first"
                                    .into(),
                            ),
                        }
                    } else {
                        Uia::sdk(e)
                    }
                })
        }
    })
    .await
}

// ---------------------------------------------------------------------------
// Ignored users
// ---------------------------------------------------------------------------

/// The ignored users, sorted.
pub async fn ignored_users() -> Vec<String> {
    let Ok(client) = client() else {
        return vec![];
    };
    let mut users: Vec<String> = match client
        .account()
        .account_data::<IgnoredUserListEventContent>()
        .await
    {
        Ok(Some(raw)) => raw
            .deserialize()
            .map(|c| c.ignored_users.into_keys().map(|u| u.to_string()).collect())
            .unwrap_or_default(),
        _ => client.subscribe_to_ignore_user_list_changes().get(),
    };
    // What we changed last wins until the store has the server's echo.
    let mut pending = PENDING_IGNORES.lock().unwrap_or_else(|e| e.into_inner());
    pending.retain(|(user, ignored)| {
        let stored = users.contains(user);
        if stored == *ignored {
            return false;
        }
        if *ignored {
            users.push(user.clone());
        } else {
            users.retain(|u| u != user);
        }
        true
    });
    drop(pending);
    users.sort();
    users
}

/// Ignore-list changes sent but not yet back from sync: user → ignored.
static PENDING_IGNORES: std::sync::Mutex<Vec<(String, bool)>> = std::sync::Mutex::new(Vec::new());

pub async fn is_ignored(user_id: String) -> bool {
    ignored_users().await.contains(&user_id)
}

/// Ignores (or stops ignoring) `user_id`: their messages and invites no longer
/// reach this account.
pub async fn set_ignored(user_id: String, ignored: bool) -> Result<(), Failure> {
    let client = client()?;
    let user_id = UserId::parse(&user_id).map_err(|e| Failure::Other(e.to_string()))?;
    let account = client.account();
    let result = if ignored {
        account.ignore_user(&user_id).await
    } else {
        account.unignore_user(&user_id).await
    };
    result.map_err(|e| sdk_failure(&e))?;
    {
        let mut pending = PENDING_IGNORES.lock().unwrap_or_else(|e| e.into_inner());
        pending.retain(|(user, _)| user != user_id.as_str());
        pending.push((user_id.to_string(), ignored));
    }
    bump();
    Ok(())
}

// ---------------------------------------------------------------------------
// Cache
// ---------------------------------------------------------------------------

/// Empties the stored timelines and media; they are fetched again. Keys,
/// session and settings stay. The caller restarts.
pub async fn clear_cache() -> Result<(), Failure> {
    let client = client()?;
    client
        .event_cache()
        .clear_all_rooms()
        .await
        .map_err(|e| Failure::Other(e.to_string()))?;
    let media = client.media();
    let policy = media
        .media_retention_policy()
        .await
        .unwrap_or_else(|_| MediaRetentionPolicy::default());
    let empty = MediaRetentionPolicy::empty().with_max_cache_size(Some(0));
    if media.set_media_retention_policy(empty).await.is_ok() {
        if let Err(e) = media.clean().await {
            tracing::warn!("media cache cleanup failed: {e}");
        }
        let _ = media.set_media_retention_policy(policy).await;
    }
    tracing::info!("cache cleared");
    Ok(())
}
