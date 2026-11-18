//! Interactive verification (SAS emoji) of this session, of our other
//! sessions and of other users: requests sent and received, and the flow
//! shown by the app-wide verification sheet.
//!
//! The UI reads [`flow`]; the settings page and others start flows with
//! [`verify_this_session`], [`verify_own_device`] and [`verify_user`], and
//! refresh what they show on [`changed`].
//!
//! One flow at a time, driven by a tokio task (`drive.rs`). Each flow has a
//! generation: a task only publishes while its generation is the current
//! one, so a replaced flow can't overwrite a newer one.

mod drive;
mod labels;
mod prompt;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId, UserId};
use tokio::sync::{mpsc, watch};

pub use labels::emoji_rows;
pub use prompt::{SessionPrompt, dismiss_prompt, session_prompt};

/// Where the current verification is. One at a time, app-wide.
#[derive(Clone, Debug, PartialEq)]
pub enum Flow {
    /// We asked; waiting for the other side to accept. `with`: who / which
    /// session, for display ("your other sessions", a device name, a user).
    Requested {
        with: String,
    },
    /// Someone asks us to verify.
    Incoming {
        from: String,
    },
    /// Both sides accepted; starting the emoji comparison.
    Starting {
        with: String,
    },
    /// Compare these emojis (symbol, description) with the other screen.
    Emojis {
        with: String,
        emojis: Vec<(String, String)>,
    },
    /// We confirmed; waiting for the other side.
    WaitingConfirm {
        with: String,
    },
    Done {
        with: String,
    },
    /// Ended without verifying; `reason` is said for the user.
    Cancelled {
        reason: String,
    },
}

impl Flow {
    /// Over: only the sheet is left to close.
    pub fn is_finished(&self) -> bool {
        matches!(self, Flow::Done { .. } | Flow::Cancelled { .. })
    }
}

/// The user's answer to the current flow, from the verification sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Accept,
    Decline,
    /// The emojis match.
    Match,
    /// They don't: cancels the verification.
    Mismatch,
    /// Close the sheet / cancel whatever is in progress.
    Dismiss,
}

struct Channels {
    flow: watch::Sender<Option<Flow>>,
    changed: watch::Sender<u64>,
}

fn channels() -> &'static Channels {
    static CHANNELS: OnceLock<Channels> = OnceLock::new();
    CHANNELS.get_or_init(|| Channels {
        flow: watch::channel(None).0,
        changed: watch::channel(0).0,
    })
}

/// The flow being driven: its generation and where answers go. Replacing it
/// drops the sender, which tells the old task to cancel its verification.
struct Current {
    generation: u64,
    answers: mpsc::UnboundedSender<Answer>,
}

static CURRENT: Mutex<Option<Current>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Makes a new flow the current one.
fn begin() -> (u64, mpsc::UnboundedReceiver<Answer>) {
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    let (tx, rx) = mpsc::unbounded_channel();
    *CURRENT.lock().unwrap() = Some(Current {
        generation,
        answers: tx,
    });
    (generation, rx)
}

/// Shows `flow`, if `generation` is still the current flow's.
fn publish(generation: u64, flow: Option<Flow>) {
    let current = CURRENT.lock().unwrap();
    if current.as_ref().is_some_and(|c| c.generation == generation) {
        channels().flow.send_replace(flow);
    }
}

/// A flow is shown and not over yet.
fn busy() -> bool {
    channels()
        .flow
        .borrow()
        .as_ref()
        .is_some_and(|f| !f.is_finished())
}

fn bump_changed() {
    channels().changed.send_modify(|n| *n += 1);
}

/// The verification in progress, if any (`None`: no sheet).
pub fn flow() -> watch::Receiver<Option<Flow>> {
    channels().flow.subscribe()
}

/// Bumped whenever a verification completes (devices and identities may now
/// show as verified): pages showing that state re-read it.
pub fn changed() -> watch::Receiver<u64> {
    channels().changed.subscribe()
}

fn start(target: drive::Target) {
    let (generation, answers) = begin();
    tokio::spawn(drive::outgoing(generation, answers, target));
}

/// Asks our other sessions to verify this one.
pub fn verify_this_session() {
    start(drive::Target::ThisSession);
}

/// Verifies another of our own sessions.
pub fn verify_own_device(device_id: String) {
    start(drive::Target::OwnDevice(OwnedDeviceId::from(device_id)));
}

/// Verifies another user (in a DM with them, or a direct request).
pub fn verify_user(user_id: String) {
    match UserId::parse(&user_id) {
        Ok(user_id) => start(drive::Target::User(user_id)),
        Err(e) => tracing::warn!("verify_user: invalid user ID: {e}"),
    }
}

/// The user's answer to the current flow.
pub fn answer(answer: Answer) {
    let finished = channels()
        .flow
        .borrow()
        .as_ref()
        .is_none_or(Flow::is_finished);
    let mut current = CURRENT.lock().unwrap();
    if finished {
        // Nothing left to drive: closing just hides the sheet.
        if answer == Answer::Dismiss || answer == Answer::Decline {
            *current = None;
            channels().flow.send_replace(None);
        }
        return;
    }
    if let Some(c) = current.as_ref() {
        let _ = c.answers.send(answer);
    }
}

/// Our identity's trust in `user_id`: `Some(verified)`, `None` when they
/// have no cross-signing identity (or it's us).
pub async fn user_verified(user_id: OwnedUserId) -> Option<bool> {
    let client = crate::utils::matrix::CLIENT.get()?;
    if client.user_id() == Some(user_id.as_ref()) {
        return None;
    }
    let identity = client
        .encryption()
        .get_user_identity(&user_id)
        .await
        .ok()
        .flatten();
    let identity = match identity {
        Some(identity) => identity,
        None => client
            .encryption()
            .request_user_identity(&user_id)
            .await
            .ok()
            .flatten()?,
    };
    Some(identity.is_verified())
}

/// Starts listening for incoming verification requests on the active client.
/// Called once the client exists (`sync::start`).
pub fn listen() {
    static LISTENING: OnceLock<()> = OnceLock::new();
    if LISTENING.set(()).is_err() {
        return;
    }
    let client = crate::utils::matrix::CLIENT
        .get()
        .expect("not initialized")
        .clone();
    drive::register_handlers(&client);
    tokio::spawn(prompt::watch(client));
}

/// An incoming request, unless a flow is already in progress.
fn incoming(request: matrix_sdk::encryption::verification::VerificationRequest) {
    if busy() {
        tracing::debug!(target: "piaf::verification", "incoming request ignored: a flow is in progress");
        return;
    }
    let (generation, answers) = begin();
    tokio::spawn(drive::incoming(generation, answers, request));
}
