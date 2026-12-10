//! The tokio task driving one verification: request, then SAS.

use futures::{Stream, StreamExt};
use matrix_sdk::Client;
use matrix_sdk::encryption::VerificationState;
use matrix_sdk::encryption::verification::{
    SasState, SasVerification, Verification, VerificationRequest, VerificationRequestState,
};
use matrix_sdk::ruma::events::key::verification::VerificationMethod;
use matrix_sdk::ruma::events::key::verification::cancel::CancelCode;
use matrix_sdk::ruma::events::key::verification::request::ToDeviceKeyVerificationRequestEvent;
use matrix_sdk::ruma::events::room::message::{MessageType, OriginalSyncRoomMessageEvent};
use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId, UserId};
use tokio::sync::mpsc;

use super::labels::{self, OTHER_SESSIONS, THIS_SESSION, cancel_reason};
use super::{Answer, Flow, bump_changed, publish};
use crate::utils::matrix::CLIENT;

const TARGET: &str = "piaf::verification";

pub(super) enum Target {
    ThisSession,
    OwnDevice(OwnedDeviceId),
    User(OwnedUserId),
}

/// Incoming requests: to-device from our sessions, in a DM from others.
pub(super) fn register_handlers(client: &Client) {
    client.add_event_handler(
        |ev: ToDeviceKeyVerificationRequestEvent, client: Client| async move {
            let request = client
                .encryption()
                .get_verification_request(&ev.sender, &ev.content.transaction_id)
                .await;
            offer(request);
        },
    );
    client.add_event_handler(
        |ev: OriginalSyncRoomMessageEvent, room: matrix_sdk::Room, client: Client| async move {
            if !matches!(ev.content.msgtype, MessageType::VerificationRequest(_)) {
                return;
            }
            // The SDK's latest event skips these: the room list shows them
            // from this record instead.
            crate::utils::room_preview::note_verification_request(
                room.room_id().as_str(),
                ev.sender.as_str(),
                u64::from(ev.origin_server_ts.get()),
            );
            if client.user_id() == Some(ev.sender.as_ref()) {
                return;
            }
            let request = client
                .encryption()
                .get_verification_request(&ev.sender, &ev.event_id)
                .await;
            offer(request);
        },
    );
}

/// Shows a received request that still waits for an answer.
fn offer(request: Option<VerificationRequest>) {
    let Some(request) = request else { return };
    if request.we_started()
        || !matches!(request.state(), VerificationRequestState::Requested { .. })
    {
        return;
    }
    super::incoming(request);
}

/// A flow we start.
pub(super) async fn outgoing(
    generation: u64,
    answers: mpsc::UnboundedReceiver<Answer>,
    target: Target,
) {
    let Some(client) = CLIENT.get() else { return };
    let own = !matches!(target, Target::User(_));
    let with = match &target {
        Target::ThisSession => OTHER_SESSIONS.to_string(),
        Target::OwnDevice(id) => own_device_label(client, id).await,
        Target::User(user_id) => user_name(client, user_id).await,
    };
    publish(generation, Some(Flow::Requested { with: with.clone() }));
    let request = match send_request(client, &target).await {
        Ok(request) => request,
        Err(reason) => {
            publish(generation, Some(Flow::Cancelled { reason }));
            return;
        }
    };
    let _subscription = subscribe(&request);
    Driver::new(client, generation, answers, request, with, own)
        .run()
        .await;
}

/// With another user the verification runs as events in your DM: subscribed
/// for the flow's length, they arrive as they're sent. Unsubscribed, only
/// the room list's newest event per update gets through, and every step
/// waited for a later sync (~20 s each).
fn subscribe(request: &VerificationRequest) -> Option<crate::utils::sync::RoomSubscription> {
    crate::utils::sync::subscribe_room(request.room_id()?.as_str())
}

async fn send_request(client: &Client, target: &Target) -> Result<VerificationRequest, String> {
    let methods = vec![VerificationMethod::SasV1];
    let encryption = client.encryption();
    let result = match target {
        Target::ThisSession => {
            let user_id = client.user_id().ok_or("Not signed in")?;
            let identity = encryption
                .get_user_identity(user_id)
                .await
                .ok()
                .flatten()
                .ok_or("Encryption isn't set up on your other sessions")?;
            identity
                .request_verification_with_methods(methods)
                .await
                .map_err(|e| e.to_string())
        }
        Target::OwnDevice(device_id) => {
            let user_id = client.user_id().ok_or("Not signed in")?;
            let device = encryption
                .get_device(user_id, device_id)
                .await
                .ok()
                .flatten()
                .ok_or("This session is unknown")?;
            device
                .request_verification_with_methods(methods)
                .await
                .map_err(|e| e.to_string())
        }
        Target::User(user_id) => {
            let identity = match encryption.get_user_identity(user_id).await.ok().flatten() {
                Some(identity) => Some(identity),
                None => encryption
                    .request_user_identity(user_id)
                    .await
                    .ok()
                    .flatten(),
            }
            .ok_or("They haven't set up encryption")?;
            identity
                .request_verification_with_methods(methods)
                .await
                .map_err(|e| e.to_string())
        }
    };
    result.map_err(|e| {
        tracing::warn!(target: TARGET, "verification request failed: {e}");
        "Couldn't send the request".to_string()
    })
}

/// A flow someone else started: ask, then drive it if accepted.
pub(super) async fn incoming(
    generation: u64,
    mut answers: mpsc::UnboundedReceiver<Answer>,
    request: VerificationRequest,
) {
    let Some(client) = CLIENT.get() else { return };
    let own = request.is_self_verification();
    let _subscription = subscribe(&request);
    let from = match request.state() {
        VerificationRequestState::Requested {
            other_device_data, ..
        } if own => labels::device_label(
            other_device_data.display_name(),
            other_device_data.device_id().as_str(),
        ),
        _ => match request.room_id().and_then(|id| client.get_room(id)) {
            Some(room) => crate::utils::matrix::member_name(&room, request.other_user_id()).await,
            None => user_name(client, request.other_user_id()).await,
        },
    };
    publish(generation, Some(Flow::Incoming { from: from.clone() }));
    let mut changes = request.changes();
    loop {
        tokio::select! {
            answer = answers.recv() => match answer {
                Some(Answer::Accept) => break,
                Some(Answer::Match | Answer::Mismatch) => {}
                Some(Answer::Decline | Answer::Dismiss) | None => {
                    let _ = request.cancel().await;
                    publish(generation, None);
                    return;
                }
            },
            state = changes.next() => match state {
                Some(VerificationRequestState::Cancelled(info)) => {
                    let reason = cancel_reason(info.cancel_code(), info.cancelled_by_us(), own);
                    publish(generation, Some(Flow::Cancelled { reason }));
                    return;
                }
                Some(_) => {}
                None => return,
            },
        }
    }
    publish(generation, Some(Flow::Starting { with: from.clone() }));
    // SAS only: no QR code to scan here.
    if let Err(e) = request
        .accept_with_methods(vec![VerificationMethod::SasV1])
        .await
    {
        tracing::warn!(target: TARGET, "accepting verification failed: {e}");
        publish(
            generation,
            Some(Flow::Cancelled {
                reason: "Couldn't accept the request".to_string(),
            }),
        );
        return;
    }
    Driver::new(client, generation, answers, request, from, own)
        .run()
        .await;
}

/// What a SAS state means for the flow.
#[derive(Debug, PartialEq)]
pub(super) enum SasStep {
    /// They started: accept.
    Accept,
    Starting,
    Emojis(Vec<(String, String)>),
    /// Numbers only: we only show emojis.
    NoEmojis,
    WaitingConfirm,
    Done,
    Cancelled {
        code: CancelCode,
        by_us: bool,
    },
}

pub(super) fn sas_step(state: &SasState) -> SasStep {
    match state {
        SasState::Started { .. } => SasStep::Accept,
        SasState::Created { .. } | SasState::Accepted { .. } => SasStep::Starting,
        SasState::KeysExchanged {
            emojis: Some(sas), ..
        } => SasStep::Emojis(
            sas.emojis
                .iter()
                .map(|e| (e.symbol.to_string(), e.description.to_string()))
                .collect(),
        ),
        SasState::KeysExchanged { emojis: None, .. } => SasStep::NoEmojis,
        SasState::Confirmed => SasStep::WaitingConfirm,
        SasState::Done { .. } => SasStep::Done,
        SasState::Cancelled(info) => SasStep::Cancelled {
            code: info.cancel_code().clone(),
            by_us: info.cancelled_by_us(),
        },
    }
}

/// Whether the flow goes on.
enum Next {
    Continue,
    Stop,
}

struct Driver {
    generation: u64,
    answers: mpsc::UnboundedReceiver<Answer>,
    request: VerificationRequest,
    sas: Option<SasVerification>,
    /// Whether we accepted `sas` (their start).
    accepted: bool,
    started: bool,
    with: String,
    own: bool,
    /// This session wasn't verified when the flow began: `Done` says so.
    was_unverified: bool,
}

impl Driver {
    fn new(
        client: &Client,
        generation: u64,
        answers: mpsc::UnboundedReceiver<Answer>,
        request: VerificationRequest,
        with: String,
        own: bool,
    ) -> Self {
        let was_unverified =
            own && client.encryption().verification_state().get() == VerificationState::Unverified;
        Self {
            generation,
            answers,
            request,
            sas: None,
            accepted: false,
            started: false,
            with,
            own,
            was_unverified,
        }
    }

    fn show(&self, flow: Flow) {
        publish(self.generation, Some(flow));
    }

    fn cancelled(&self, reason: impl Into<String>) {
        self.show(Flow::Cancelled {
            reason: reason.into(),
        });
    }

    async fn run(mut self) {
        let mut request_changes = self.request.changes();
        let mut sas_changes: Option<std::pin::Pin<Box<dyn Stream<Item = SasState> + Send>>> = None;
        let mut pending = Some(self.request.state());
        loop {
            if let Some(state) = pending.take() {
                if let Next::Stop = self.on_request(state, &mut sas_changes).await {
                    return;
                }
                continue;
            }
            tokio::select! {
                state = request_changes.next() => match state {
                    Some(state) => pending = Some(state),
                    None => return,
                },
                Some(state) = next_sas(&mut sas_changes) => {
                    if let Next::Stop = self.on_sas(state).await {
                        return;
                    }
                }
                answer = self.answers.recv() => {
                    if let Next::Stop = self.on_answer(answer).await {
                        return;
                    }
                }
            }
        }
    }

    async fn on_request(
        &mut self,
        state: VerificationRequestState,
        sas_changes: &mut Option<std::pin::Pin<Box<dyn Stream<Item = SasState> + Send>>>,
    ) -> Next {
        match state {
            VerificationRequestState::Created { .. }
            | VerificationRequestState::Requested { .. } => Next::Continue,
            VerificationRequestState::Ready {
                other_device_data, ..
            } => {
                self.name_session(
                    other_device_data.display_name(),
                    other_device_data.device_id().as_str(),
                );
                if std::mem::replace(&mut self.started, true) || self.sas.is_some() {
                    return Next::Continue;
                }
                self.show(Flow::Starting {
                    with: self.with.clone(),
                });
                // Both sides may start: the SDK keeps one (the smaller ID's).
                match self.request.start_sas().await {
                    Ok(Some(sas)) => self.follow(sas, sas_changes).await,
                    Ok(None) => {
                        let _ = self.request.cancel().await;
                        self.cancelled("The other side can't verify with emojis");
                        Next::Stop
                    }
                    Err(e) => {
                        tracing::warn!(target: TARGET, "starting SAS failed: {e}");
                        self.cancelled("Verification failed");
                        Next::Stop
                    }
                }
            }
            VerificationRequestState::Transitioned { verification } => match verification {
                Verification::SasV1(sas) => {
                    let device = sas.other_device().clone();
                    self.name_session(device.display_name(), device.device_id().as_str());
                    self.follow(sas, sas_changes).await
                }
                _ => {
                    let _ = self.request.cancel().await;
                    self.cancelled("Only emoji verification is supported");
                    Next::Stop
                }
            },
            VerificationRequestState::Done => {
                self.done();
                Next::Stop
            }
            VerificationRequestState::Cancelled(info) => {
                self.cancelled(cancel_reason(
                    info.cancel_code(),
                    info.cancelled_by_us(),
                    self.own,
                ));
                Next::Stop
            }
        }
    }

    /// Our session's name, once the request says which one answered.
    fn name_session(&mut self, display_name: Option<&str>, device_id: &str) {
        if self.own {
            self.with = labels::device_label(display_name, device_id);
        }
    }

    /// Follows `sas` (ours, or theirs when both started and theirs won).
    async fn follow(
        &mut self,
        sas: SasVerification,
        sas_changes: &mut Option<std::pin::Pin<Box<dyn Stream<Item = SasState> + Send>>>,
    ) -> Next {
        // Subscribe before reading the state, so no change falls between.
        *sas_changes = Some(Box::pin(sas.changes()));
        let state = sas.state();
        self.sas = Some(sas);
        self.accepted = false;
        self.on_sas(state).await
    }

    async fn on_sas(&mut self, state: SasState) -> Next {
        let Some(sas) = self.sas.clone() else {
            return Next::Continue;
        };
        match sas_step(&state) {
            SasStep::Accept => {
                if !std::mem::replace(&mut self.accepted, true) {
                    self.show(Flow::Starting {
                        with: self.with.clone(),
                    });
                    if let Err(e) = sas.accept().await {
                        tracing::warn!(target: TARGET, "accepting SAS failed: {e}");
                        self.cancelled("Verification failed");
                        return Next::Stop;
                    }
                }
                Next::Continue
            }
            SasStep::Starting => {
                self.show(Flow::Starting {
                    with: self.with.clone(),
                });
                Next::Continue
            }
            SasStep::Emojis(emojis) => {
                self.show(Flow::Emojis {
                    with: self.with.clone(),
                    emojis,
                });
                Next::Continue
            }
            SasStep::NoEmojis => {
                let _ = sas.cancel().await;
                self.cancelled("The other side can't verify with emojis");
                Next::Stop
            }
            SasStep::WaitingConfirm => {
                self.show(Flow::WaitingConfirm {
                    with: self.with.clone(),
                });
                Next::Continue
            }
            SasStep::Done => {
                self.done();
                Next::Stop
            }
            SasStep::Cancelled { code, by_us } => {
                self.cancelled(cancel_reason(&code, by_us, self.own));
                Next::Stop
            }
        }
    }

    async fn on_answer(&mut self, answer: Option<Answer>) -> Next {
        match answer {
            Some(Answer::Match) => {
                if let Some(sas) = &self.sas
                    && let Err(e) = sas.confirm().await
                {
                    tracing::warn!(target: TARGET, "confirming SAS failed: {e}");
                    self.cancelled("Verification failed");
                    return Next::Stop;
                }
                Next::Continue
            }
            Some(Answer::Mismatch) => {
                if let Some(sas) = &self.sas {
                    let _ = sas.mismatch().await;
                }
                self.cancelled("The emojis didn't match");
                Next::Stop
            }
            Some(Answer::Accept) => Next::Continue,
            // Closed, or replaced by a newer flow (the sender is gone).
            Some(Answer::Decline | Answer::Dismiss) | None => {
                match &self.sas {
                    Some(sas) => {
                        let _ = sas.cancel().await;
                    }
                    None => {
                        let _ = self.request.cancel().await;
                    }
                }
                publish(self.generation, None);
                Next::Stop
            }
        }
    }

    fn done(&self) {
        let with = if self.was_unverified {
            THIS_SESSION.to_string()
        } else {
            self.with.clone()
        };
        self.show(Flow::Done { with });
        bump_changed();
    }
}

async fn next_sas(
    changes: &mut Option<std::pin::Pin<Box<dyn Stream<Item = SasState> + Send>>>,
) -> Option<SasState> {
    match changes {
        Some(stream) => stream.next().await,
        None => std::future::pending().await,
    }
}

/// One of our sessions: its name, else its ID.
async fn own_device_label(client: &Client, device_id: &OwnedDeviceId) -> String {
    let Some(user_id) = client.user_id() else {
        return device_id.to_string();
    };
    let device = client
        .encryption()
        .get_device(user_id, device_id)
        .await
        .ok()
        .flatten();
    labels::device_label(
        device.as_ref().and_then(|d| d.display_name()),
        device_id.as_str(),
    )
}

/// A user's display name: from our DM with them, else their profile.
async fn user_name(client: &Client, user_id: &UserId) -> String {
    if let Some(room) = client.get_dm_room(user_id) {
        return crate::utils::matrix::member_name(&room, user_id).await;
    }
    let profile = client.account().fetch_user_profile_of(user_id).await.ok();
    let name = profile
        .as_ref()
        .and_then(|p| p.get("displayname"))
        .and_then(|v| v.as_str());
    labels::user_label(name, user_id.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sas_states_map_to_steps() {
        assert_eq!(sas_step(&SasState::Confirmed), SasStep::WaitingConfirm);
        assert_eq!(
            sas_step(&SasState::KeysExchanged {
                emojis: None,
                decimals: (1, 2, 3)
            }),
            SasStep::NoEmojis
        );
        assert_eq!(
            sas_step(&SasState::Done {
                verified_devices: vec![],
                verified_identities: vec![]
            }),
            SasStep::Done
        );
    }
}
