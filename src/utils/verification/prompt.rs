//! The home page's nudge while this session isn't verified: verify it with
//! another session, or set encryption up when there is none.

use std::sync::OnceLock;

use futures::StreamExt;
use matrix_sdk::Client;
use matrix_sdk::encryption::VerificationState;
use tokio::sync::watch;

/// What the home page suggests about this session.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SessionPrompt {
    None,
    /// Cross-signing exists (another session set it up): verify with it.
    Verify,
    /// No cross-signing yet: set encryption up (security settings).
    SetUp,
}

impl SessionPrompt {
    fn key(self) -> &'static str {
        match self {
            SessionPrompt::None => "",
            SessionPrompt::Verify => "verify",
            SessionPrompt::SetUp => "setup",
        }
    }
}

const DISMISSED_FILE: &str = "verification_prompt_dismissed";

fn sender() -> &'static watch::Sender<SessionPrompt> {
    static PROMPT: OnceLock<watch::Sender<SessionPrompt>> = OnceLock::new();
    PROMPT.get_or_init(|| watch::channel(SessionPrompt::None).0)
}

/// The prompt to show (`None` once verified or dismissed).
pub fn session_prompt() -> watch::Receiver<SessionPrompt> {
    sender().subscribe()
}

/// Hides the current prompt for this account; a different one shows again.
pub fn dismiss_prompt() {
    let current = *sender().borrow();
    sender().send_replace(SessionPrompt::None);
    if let Some(dir) = crate::utils::matrix::account_dir() {
        let path = dir.join(DISMISSED_FILE);
        tokio::spawn(async move {
            if let Err(e) = tokio::fs::write(&path, current.key()).await {
                tracing::warn!("verification prompt: saving dismissal failed: {e}");
            }
        });
    }
}

fn dismissed() -> Option<String> {
    let dir = crate::utils::matrix::account_dir()?;
    std::fs::read_to_string(dir.join(DISMISSED_FILE)).ok()
}

/// The prompt for this session's state; `dismissed`: the prompt the user hid.
pub(super) fn prompt_for(
    state: VerificationState,
    has_identity: bool,
    dismissed: Option<&str>,
) -> SessionPrompt {
    let prompt = match state {
        VerificationState::Unverified if has_identity => SessionPrompt::Verify,
        VerificationState::Unverified => SessionPrompt::SetUp,
        VerificationState::Verified | VerificationState::Unknown => SessionPrompt::None,
    };
    if dismissed == Some(prompt.key()) {
        SessionPrompt::None
    } else {
        prompt
    }
}

/// Keeps the prompt in line with the session's verification state and our
/// identity (it appears when another session sets cross-signing up).
pub(super) async fn watch(client: Client) {
    let encryption = client.encryption();
    let mut states = encryption.verification_state();
    let mut identities = encryption.user_identities_stream().await.ok();
    let mut changed = super::changed();
    loop {
        let state = states.get();
        let has_identity = match client.user_id() {
            Some(user_id) => encryption
                .get_user_identity(user_id)
                .await
                .ok()
                .flatten()
                .is_some(),
            None => false,
        };
        let dismissed = dismissed();
        let prompt = prompt_for(state, has_identity, dismissed.as_deref());
        sender().send_if_modified(|current| std::mem::replace(current, prompt) != prompt);
        tokio::select! {
            next = states.next() => if next.is_none() { return },
            Some(_) = async {
                match identities.as_mut() {
                    Some(stream) => stream.next().await,
                    None => std::future::pending().await,
                }
            } => {}
            result = changed.changed() => if result.is_err() { return },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_follows_state_and_dismissal() {
        use VerificationState::*;
        assert_eq!(prompt_for(Unverified, true, None), SessionPrompt::Verify);
        assert_eq!(prompt_for(Unverified, false, None), SessionPrompt::SetUp);
        assert_eq!(prompt_for(Verified, true, None), SessionPrompt::None);
        assert_eq!(prompt_for(Unknown, false, None), SessionPrompt::None);
        assert_eq!(
            prompt_for(Unverified, true, Some("verify")),
            SessionPrompt::None
        );
        // Hiding "set up" doesn't hide "verify" once cross-signing exists.
        assert_eq!(
            prompt_for(Unverified, true, Some("setup")),
            SessionPrompt::Verify
        );
    }
}
