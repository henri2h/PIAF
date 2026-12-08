//! Encryption set-up of the active account: recovery (secret storage + key
//! backup, opened with a recovery key or a recovery password), cross-signing, this session's
//! verification and the account's sessions. All of it runs on tokio (call
//! through `on_tokio`). Never log the recovery key or the password.

use std::future::Future;
use std::sync::{Mutex, OnceLock};

use futures::StreamExt;
use matrix_sdk::encryption::backups::{BackupState, UploadState};
use matrix_sdk::encryption::recovery::{EnableProgress, RecoveryError, RecoveryState};
use matrix_sdk::encryption::secret_storage::SecretStorageError;
use matrix_sdk::encryption::{CrossSigningResetAuthType, VerificationState};
use matrix_sdk::ruma::OwnedDeviceId;
use matrix_sdk::ruma::api::client::uiaa::{
    self, AuthData, AuthType, MatrixUserIdentifier, UiaaInfo, UserIdentifier,
};
use matrix_sdk::ruma::events::GlobalAccountDataEventType;
use matrix_sdk::ruma::events::secret_storage::default_key::SecretStorageDefaultKeyEventContent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::{Client, HttpError};
use tokio::sync::watch;

use super::matrix::CLIENT;

/// What the security page shows about the account's encryption.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub recovery: RecoveryState,
    /// Secret storage also opens with a recovery password (passphrase).
    pub has_passphrase: bool,
    pub backup: Backup,
    /// This session, cross-signed by our identity.
    pub session: VerificationState,
    /// The account has a cross-signing identity on the server.
    pub has_identity: bool,
    /// Another session of ours could verify this one.
    pub can_verify_with_device: bool,
    /// The private cross-signing keys this session holds.
    pub keys: Keys,
    /// This session's ed25519 key, in groups of 4.
    pub fingerprint: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Keys {
    pub master: bool,
    pub self_signing: bool,
    pub user_signing: bool,
}

/// The server-side key backup, as this session sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Backup {
    Off,
    /// Being created, enabled, resumed or downloaded.
    Starting,
    /// Uploading room keys: percent done.
    Uploading(u8),
    UpToDate,
}

/// A long step in progress: what is happening, and how far when known.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub label: &'static str,
    pub percent: Option<u8>,
}

/// Why an action failed, in words for the user.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// The server asks for the account password (retry with it).
    NeedsPassword,
    WrongPassword,
    WrongKey,
    NoConnection,
    /// The account has no recovery to open.
    NotSetUp,
    /// A key backup this session can't open exists already.
    BackupExists,
    /// The server wants the action approved in a browser.
    BrowserNeeded,
    /// Cross-signing exists but this session doesn't hold its keys.
    NotVerified,
    Other(String),
}

impl Failure {
    pub fn message(&self) -> String {
        match self {
            Self::NeedsPassword => "Your password is needed to continue".into(),
            Self::WrongPassword => "Wrong password".into(),
            Self::WrongKey => "That recovery key is not correct".into(),
            Self::NoConnection => "No connection. Check your network and try again".into(),
            Self::NotSetUp => "Recovery isn't set up for this account".into(),
            Self::BackupExists => "Your account already has a key backup that this session \
                can't open. Enter its recovery key, or replace it with a new one."
                .into(),
            Self::BrowserNeeded => "Your server asks you to approve this in a browser, \
                which PIAF can't do yet"
                .into(),
            Self::NotVerified => "Verify this session first".into(),
            Self::Other(e) => format!("Something went wrong: {e}"),
        }
    }
}

fn client() -> Result<Client, Failure> {
    CLIENT
        .get()
        .cloned()
        .ok_or_else(|| Failure::Other("not signed in".into()))
}

// ---------------------------------------------------------------------------
// Change notifications
// ---------------------------------------------------------------------------

struct Channels {
    changed: watch::Sender<u64>,
    progress: watch::Sender<Option<Progress>>,
    /// The latest backup upload state (the SDK keeps it private).
    upload: Mutex<Option<(usize, usize)>>,
}

fn channels() -> &'static Channels {
    static CHANNELS: OnceLock<Channels> = OnceLock::new();
    CHANNELS.get_or_init(|| Channels {
        changed: watch::channel(0).0,
        progress: watch::channel(None).0,
        upload: Mutex::new(None),
    })
}

fn bump() {
    channels().changed.send_modify(|n| *n += 1);
}

fn set_progress(progress: Option<Progress>) {
    channels().progress.send_replace(progress);
}

/// Bumped when the recovery, backup or verification state changed: pages
/// showing it re-read [`status`]. Starts watching the client on first call.
pub fn changes() -> watch::Receiver<u64> {
    static WATCHING: OnceLock<()> = OnceLock::new();
    if let Some(client) = CLIENT.get().cloned() {
        WATCHING.get_or_init(|| {
            tokio::spawn(watch_client(client));
        });
    }
    channels().changed.subscribe()
}

/// The long step in progress (set up, reset), for the flow's spinner.
pub fn progress() -> watch::Receiver<Option<Progress>> {
    channels().progress.subscribe()
}

async fn watch_client(client: Client) {
    let enc = client.encryption();
    let mut recovery = enc.recovery().state_stream();
    let mut backup = enc.backups().state_stream();
    let mut verification = enc.verification_state();
    let mut upload = enc
        .backups()
        .wait_for_steady_state()
        .subscribe_to_progress();
    loop {
        tokio::select! {
            Some(_) = recovery.next() => bump(),
            Some(_) = backup.next() => bump(),
            Some(_) = verification.next() => bump(),
            Some(state) = upload.next() => {
                let counts = match state {
                    Ok(UploadState::Uploading(c)) => Some((c.backed_up, c.total)),
                    Ok(UploadState::Done) => None,
                    _ => continue,
                };
                *channels().upload.lock().unwrap() = counts;
                bump();
            }
            else => break,
        }
    }
}

// ---------------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------------

pub async fn status() -> Result<Status, Failure> {
    let client = client()?;
    let enc = client.encryption();
    let keys = enc
        .cross_signing_status()
        .await
        .map(|s| Keys {
            master: s.has_master,
            self_signing: s.has_self_signing,
            user_signing: s.has_user_signing,
        })
        .unwrap_or_default();
    let has_identity = match client.user_id() {
        Some(user_id) => enc
            .get_user_identity(user_id)
            .await
            .ok()
            .flatten()
            .is_some(),
        None => false,
    };
    let can_verify_with_device = enc.has_devices_to_verify_against().await.unwrap_or(false);
    let upload = *channels().upload.lock().unwrap();
    let backup = backup_of(
        enc.backups().state(),
        enc.backups().are_enabled().await,
        upload,
    );
    let recovery = enc.recovery().state();
    let has_passphrase = recovery != RecoveryState::Disabled && has_passphrase(&client).await;
    Ok(Status {
        recovery,
        has_passphrase,
        backup,
        session: enc.verification_state().get(),
        has_identity,
        can_verify_with_device,
        keys,
        fingerprint: enc.ed25519_key().await.map(|k| group_by_4(&k)),
    })
}

fn backup_of(state: BackupState, enabled: bool, upload: Option<(usize, usize)>) -> Backup {
    match state {
        BackupState::Enabled => match upload {
            Some((done, total)) if done < total => Backup::Uploading(percent(done, total)),
            _ => Backup::UpToDate,
        },
        BackupState::Unknown if enabled => Backup::UpToDate,
        BackupState::Unknown => Backup::Off,
        _ => Backup::Starting,
    }
}

fn percent(done: usize, total: usize) -> u8 {
    (done.min(total) * 100)
        .checked_div(total)
        .map_or(100, |p| p as u8)
}

/// Whether the default secret storage key has a passphrase. Read from the
/// store (the room list syncs global account data), else from the server:
/// a fresh session may not have the account data yet.
async fn has_passphrase(client: &Client) -> bool {
    let account = client.account();
    let default_type = GlobalAccountDataEventType::SecretStorageDefaultKey;
    let default = match account.account_data_raw(default_type.clone()).await {
        Ok(Some(raw)) => Some(raw.cast_unchecked()),
        _ => account
            .fetch_account_data(default_type)
            .await
            .ok()
            .flatten()
            .map(|raw| raw.cast_unchecked()),
    };
    let Some(default) =
        default.and_then(|raw: Raw<SecretStorageDefaultKeyEventContent>| raw.deserialize().ok())
    else {
        return false;
    };
    let key_type = GlobalAccountDataEventType::SecretStorageKey(default.key_id);
    let key = match account.account_data_raw(key_type.clone()).await {
        Ok(Some(raw)) => Some(raw),
        _ => account.fetch_account_data(key_type).await.ok().flatten(),
    };
    key.and_then(|raw| {
        raw.get_field::<serde::de::IgnoredAny>("passphrase")
            .ok()
            .flatten()
    })
    .is_some()
}

/// Whether the server has our cross-signing identity. Asked directly: after
/// a failed upload the store already holds the identity we created.
async fn server_has_identity(client: &Client) -> Result<bool, Failure> {
    use matrix_sdk::ruma::api::client::keys::get_keys;
    let user_id = client.user_id().ok_or(Failure::NotSetUp)?.to_owned();
    let mut request = get_keys::v3::Request::new();
    request.device_keys.insert(user_id.clone(), Vec::new());
    let response = client.send(request).await.map_err(|e| http_failure(&e))?;
    Ok(response.master_keys.contains_key(&user_id))
}

// ---------------------------------------------------------------------------
// Recovery
// ---------------------------------------------------------------------------

/// Sets up recovery: cross-signing if the account has none (`password` when
/// the server asks for it), a key backup (`replace_backup`: deletes one this
/// session can't open) and secret storage, which `passphrase` opens too.
/// Returns the new recovery key.
pub async fn set_up(
    password: Option<String>,
    replace_backup: bool,
    passphrase: Option<String>,
) -> Result<String, Failure> {
    let result = set_up_inner(password, replace_backup, passphrase).await;
    set_progress(None);
    bump();
    result
}

async fn set_up_inner(
    password: Option<String>,
    replace_backup: bool,
    passphrase: Option<String>,
) -> Result<String, Failure> {
    let client = client()?;
    let enc = client.encryption();
    set_progress(Some(Progress {
        label: "Preparing…",
        percent: None,
    }));
    if !server_has_identity(&client).await? {
        let c = client.clone();
        with_password(&client, password.as_deref(), move |auth| {
            let c = c.clone();
            async move {
                c.encryption()
                    .bootstrap_cross_signing(auth)
                    .await
                    .map_err(Uia::sdk)
            }
        })
        .await?;
    } else if !enc
        .cross_signing_status()
        .await
        .is_some_and(|s| s.is_complete())
    {
        return Err(Failure::NotVerified);
    }
    if replace_backup {
        enc.backups()
            .disable_and_delete()
            .await
            .map_err(|e| sdk_failure(&e))?;
    }
    enable(&client, passphrase.as_deref()).await
}

/// `recovery().enable()`, with progress.
async fn enable(client: &Client, passphrase: Option<&str>) -> Result<String, Failure> {
    let recovery = client.encryption().recovery();
    tracing::info!("recovery: creating the backup and recovery key");
    // Not waiting for every room key to reach the backup: on an account with
    // a long history that can take minutes (or stall), and the new key must
    // be shown as soon as it exists. The upload goes on in the background;
    // the Key backup row shows its progress.
    let mut enable = recovery.enable();
    if let Some(passphrase) = passphrase {
        enable = enable.with_passphrase(passphrase);
    }
    let mut updates = enable.subscribe_to_progress();
    let reporter = tokio::spawn(async move {
        while let Some(Ok(update)) = updates.next().await {
            let progress = match &update {
                EnableProgress::Starting => continue,
                EnableProgress::CreatingBackup => Progress {
                    label: "Creating your key backup…",
                    percent: None,
                },
                EnableProgress::CreatingRecoveryKey => Progress {
                    label: "Creating your recovery key…",
                    percent: None,
                },
                EnableProgress::BackingUp(c) => Progress {
                    label: "Backing up your keys…",
                    percent: Some(percent(c.backed_up, c.total)),
                },
                EnableProgress::RoomKeyUploadError | EnableProgress::Done { .. } => break,
            };
            set_progress(Some(progress));
        }
    });
    let result = enable.await.map_err(|e| recovery_failure(&e));
    reporter.abort();
    tracing::info!(ok = result.is_ok(), "recovery: set up finished");
    if let Err(e) = &result {
        tracing::warn!("Recovery set-up failed: {e:?}");
    }
    result
}

/// Opens secret storage with a recovery key or passphrase: this session
/// gets the cross-signing keys (it becomes verified) and the backup key.
pub async fn recover(key_or_phrase: String) -> Result<(), Failure> {
    let client = client()?;
    let result = client
        .encryption()
        .recovery()
        .recover(&key_or_phrase)
        .await
        .map_err(|e| recovery_failure(&e));
    if let Err(e) = &result {
        tracing::info!("Recovery failed: {e:?}");
    }
    bump();
    result
}

/// A new recovery key, which `passphrase` opens too; the old key and
/// password stop working.
pub async fn change_key(passphrase: Option<String>) -> Result<String, Failure> {
    let client = client()?;
    set_progress(Some(Progress {
        label: "Creating your new recovery key…",
        percent: None,
    }));
    let recovery = client.encryption().recovery();
    let mut reset = recovery.reset_key();
    if let Some(passphrase) = passphrase.as_deref() {
        reset = reset.with_passphrase(passphrase);
    }
    let result = reset.await.map_err(|e| recovery_failure(&e));
    set_progress(None);
    bump();
    result
}

/// Starts over: a new cross-signing identity (other sessions and people must
/// verify again), a new backup and recovery key. For accounts whose old
/// recovery key and sessions are lost. Returns the new recovery key.
pub async fn reset_identity(password: Option<String>) -> Result<String, Failure> {
    let result = reset_identity_inner(password).await;
    set_progress(None);
    bump();
    result
}

async fn reset_identity_inner(password: Option<String>) -> Result<String, Failure> {
    let client = client()?;
    set_progress(Some(Progress {
        label: "Resetting your encryption…",
        percent: None,
    }));
    let recovery = client.encryption().recovery();
    tracing::info!("recovery: resetting the identity");
    let handle = recovery
        .reset_identity()
        .await
        .map_err(|e| recovery_failure(&e))?;
    tracing::info!(
        needs_auth = handle.is_some(),
        "recovery: new identity created"
    );
    if let Some(handle) = handle {
        match handle.auth_type() {
            CrossSigningResetAuthType::Uiaa(info) => {
                let Some(password) = password.as_deref() else {
                    handle.cancel().await;
                    return Err(if supports_password(info) {
                        Failure::NeedsPassword
                    } else {
                        Failure::BrowserNeeded
                    });
                };
                let auth = password_auth(&client, password, info.session.clone())?;
                tracing::info!("recovery: uploading the new identity with the password");
                if let Err(e) = handle.reset(Some(auth)).await {
                    handle.cancel().await;
                    return Err(match &e {
                        RecoveryError::Sdk(sdk) if sdk.as_uiaa_response().is_some() => {
                            Failure::WrongPassword
                        }
                        _ => recovery_failure(&e),
                    });
                }
            }
            CrossSigningResetAuthType::OAuth(_) => {
                handle.cancel().await;
                return Err(Failure::BrowserNeeded);
            }
        }
    }
    tracing::info!("recovery: identity uploaded");
    enable(&client, None).await
}

// ---------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------

/// One of the account's sessions (devices).
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: String,
    pub name: String,
    /// Cross-signed by our identity (this session: its verification state).
    pub verified: bool,
    pub current: bool,
    pub last_seen_ms: Option<u64>,
}

/// The account's sessions, this one first, then by last activity.
pub async fn sessions() -> Result<Vec<Session>, Failure> {
    use matrix_sdk::ruma::api::client::device::get_devices;
    let client = client()?;
    let enc = client.encryption();
    let own_id = client
        .device_id()
        .map(|d| d.to_string())
        .unwrap_or_default();
    let this_verified = enc.verification_state().get() == VerificationState::Verified;
    let response = client
        .send(get_devices::v3::Request::new())
        .await
        .map_err(|e| http_failure(&e))?;
    let crypto = match client.user_id() {
        Some(user_id) => enc.get_user_devices(user_id).await.ok(),
        None => None,
    };
    let mut list: Vec<Session> = response
        .devices
        .into_iter()
        .map(|d| {
            let id = d.device_id.to_string();
            let current = id == own_id;
            let device = crypto.as_ref().and_then(|c| c.get(&d.device_id));
            let name = d
                .display_name
                .clone()
                .or_else(|| {
                    device
                        .as_ref()
                        .and_then(|x| x.display_name().map(String::from))
                })
                .unwrap_or_else(|| id.clone());
            let verified = if current {
                this_verified
            } else {
                device.is_some_and(|x| x.is_cross_signed_by_owner())
            };
            Session {
                id,
                name,
                verified,
                current,
                last_seen_ms: d.last_seen_ts.map(|ts| u64::from(ts.get())),
            }
        })
        .collect();
    list.sort_by(|a, b| {
        b.current
            .cmp(&a.current)
            .then(b.last_seen_ms.cmp(&a.last_seen_ms))
    });
    Ok(list)
}

pub async fn rename_session(id: String, name: String) -> Result<(), Failure> {
    let client = client()?;
    let device_id: OwnedDeviceId = id.into();
    client
        .rename_device(&device_id, name.trim())
        .await
        .map(|_| ())
        .map_err(|e| http_failure(&e))
}

/// Signs these sessions out (`password` when the server asks for it).
pub async fn sign_out_sessions(ids: Vec<String>, password: Option<String>) -> Result<(), Failure> {
    let client = client()?;
    let ids: Vec<OwnedDeviceId> = ids.into_iter().map(Into::into).collect();
    let c = client.clone();
    let result = with_password(&client, password.as_deref(), move |auth| {
        let (c, ids) = (c.clone(), ids.clone());
        async move {
            c.delete_devices(&ids, auth)
                .await
                .map(|_| ())
                .map_err(|e| Uia::http(&e))
        }
    })
    .await;
    bump();
    result
}

// ---------------------------------------------------------------------------
// User-interactive auth and errors
// ---------------------------------------------------------------------------

/// A failed attempt: the server's UIA challenge, if that's what it was.
pub(crate) struct Uia {
    pub(crate) challenge: Option<UiaaInfo>,
    pub(crate) failure: Failure,
}

impl Uia {
    pub(crate) fn sdk(e: matrix_sdk::Error) -> Self {
        Self {
            challenge: e.as_uiaa_response().cloned(),
            failure: sdk_failure(&e),
        }
    }

    pub(crate) fn http(e: &HttpError) -> Self {
        Self {
            challenge: e.as_uiaa_response().cloned(),
            failure: http_failure(e),
        }
    }
}

/// Runs `call` without auth; when the server answers with a password
/// challenge, again with `password` (else [`Failure::NeedsPassword`]).
pub(crate) async fn with_password<T, F, Fut>(
    client: &Client,
    password: Option<&str>,
    mut call: F,
) -> Result<T, Failure>
where
    F: FnMut(Option<AuthData>) -> Fut,
    Fut: Future<Output = Result<T, Uia>>,
{
    let challenge = match call(None).await {
        Ok(value) => return Ok(value),
        Err(Uia {
            challenge: Some(challenge),
            ..
        }) => challenge,
        Err(e) => return Err(e.failure),
    };
    if !supports_password(&challenge) {
        return Err(Failure::BrowserNeeded);
    }
    let Some(password) = password else {
        return Err(Failure::NeedsPassword);
    };
    let auth = password_auth(client, password, challenge.session.clone())?;
    match call(Some(auth)).await {
        Ok(value) => Ok(value),
        // Challenged again: the password was refused.
        Err(Uia {
            challenge: Some(_), ..
        }) => Err(Failure::WrongPassword),
        Err(e) => Err(e.failure),
    }
}

fn supports_password(challenge: &UiaaInfo) -> bool {
    challenge
        .flows
        .iter()
        .any(|flow| flow.stages == [AuthType::Password])
}

fn password_auth(
    client: &Client,
    password: &str,
    session: Option<String>,
) -> Result<AuthData, Failure> {
    let user_id = client.user_id().ok_or(Failure::NotSetUp)?;
    let mut auth = uiaa::Password::new(
        UserIdentifier::Matrix(MatrixUserIdentifier::new(user_id.to_string())),
        password.to_owned(),
    );
    auth.session = session;
    Ok(AuthData::Password(auth))
}

fn recovery_failure(e: &RecoveryError) -> Failure {
    match e {
        RecoveryError::BackupExistsOnServer => Failure::BackupExists,
        RecoveryError::Sdk(e) => sdk_failure(e),
        RecoveryError::SecretStorage(e) => match e {
            SecretStorageError::SecretStorageKey(_) => Failure::WrongKey,
            SecretStorageError::MissingKeyInfo { .. } => Failure::NotSetUp,
            SecretStorageError::Sdk(e) => sdk_failure(e),
            other => Failure::Other(other.to_string()),
        },
    }
}

pub(crate) fn sdk_failure(e: &matrix_sdk::Error) -> Failure {
    match e {
        matrix_sdk::Error::Http(e) => http_failure(e),
        other => Failure::Other(other.to_string()),
    }
}

pub(crate) fn http_failure(e: &HttpError) -> Failure {
    match e {
        HttpError::Reqwest(_) => Failure::NoConnection,
        HttpError::Cached(inner) => http_failure(inner),
        other => Failure::Other(other.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Recovery key text
// ---------------------------------------------------------------------------

const BASE58: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
const KEY_PREFIX: [u8; 2] = [0x8b, 0x01];
/// Prefix, 32 key bytes, parity.
const KEY_BYTES: usize = 35;

/// A recovery password shorter than this is refused.
pub const MIN_PASSPHRASE_CHARS: usize = 10;

/// Checks a new recovery password and its confirmation; returns it trimmed
/// (unlocking trims what is typed too).
pub fn check_new_passphrase(passphrase: &str, confirm: &str) -> Result<String, String> {
    let passphrase = passphrase.trim();
    if passphrase.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(format!("Use at least {MIN_PASSPHRASE_CHARS} characters"));
    }
    if passphrase != confirm.trim() {
        return Err("The passwords don't match".into());
    }
    Ok(passphrase.to_string())
}

/// What the user typed in the recovery key field.
#[derive(Clone, Debug, PartialEq)]
pub enum KeyInput {
    Empty,
    /// A well-formed recovery key, in groups of 4.
    Key(String),
    /// Looks like a key but isn't one (typo, missing characters).
    Invalid,
    /// Anything else: tried as a security phrase.
    Phrase(String),
}

/// Checks a typed recovery key (spaces optional) before sending it: base58,
/// 35 bytes, the key prefix and parity byte (spec: "Key representation").
pub fn check_key_input(input: &str) -> KeyInput {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return KeyInput::Empty;
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    let base58 = compact.bytes().all(|b| BASE58.contains(&b));
    // A key is 48 characters; a phrase with no space this long is unlikely.
    if !base58 || compact.len() < 40 || compact.len() > 60 {
        return KeyInput::Phrase(trimmed.to_string());
    }
    match base58_decode(&compact) {
        Some(bytes) if is_valid_key(&bytes) => KeyInput::Key(group_by_4(&compact)),
        _ => KeyInput::Invalid,
    }
}

fn is_valid_key(bytes: &[u8]) -> bool {
    bytes.len() == KEY_BYTES
        && bytes[..2] == KEY_PREFIX
        && bytes[..KEY_BYTES - 1].iter().fold(0u8, |acc, b| acc ^ b) == bytes[KEY_BYTES - 1]
}

fn base58_decode(text: &str) -> Option<Vec<u8>> {
    // Big-endian base-256 digits of the number.
    let mut bytes: Vec<u8> = Vec::new();
    for ch in text.bytes() {
        let mut carry = BASE58.iter().position(|&b| b == ch)? as u32;
        for byte in bytes.iter_mut().rev() {
            carry += u32::from(*byte) * 58;
            *byte = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            bytes.insert(0, (carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    let zeros = text.bytes().take_while(|&b| b == b'1').count();
    let mut out = vec![0u8; zeros];
    out.extend(bytes);
    Some(out)
}

/// `text` without spaces, in groups of 4 separated by spaces.
pub fn group_by_4(text: &str) -> String {
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    chars
        .chunks(4)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base58_encode(bytes: &[u8]) -> String {
        let mut digits: Vec<u8> = Vec::new();
        for &byte in bytes {
            let mut carry = u32::from(byte);
            for d in digits.iter_mut() {
                carry += u32::from(*d) << 8;
                *d = (carry % 58) as u8;
                carry /= 58;
            }
            while carry > 0 {
                digits.push((carry % 58) as u8);
                carry /= 58;
            }
        }
        let zeros = bytes.iter().take_while(|&&b| b == 0).count();
        std::iter::repeat_n('1', zeros)
            .chain(digits.iter().rev().map(|&d| BASE58[d as usize] as char))
            .collect()
    }

    fn sample_key() -> String {
        let mut bytes = KEY_PREFIX.to_vec();
        bytes.extend((0..32u8).map(|i| i.wrapping_mul(37).wrapping_add(11)));
        let parity = bytes.iter().fold(0u8, |acc, b| acc ^ b);
        bytes.push(parity);
        base58_encode(&bytes)
    }

    #[test]
    fn decode_roundtrip() {
        let bytes = [0u8, 0, 1, 2, 255, 128, 7];
        assert_eq!(base58_decode(&base58_encode(&bytes)).unwrap(), bytes);
    }

    #[test]
    fn accepts_key_with_or_without_spaces() {
        let key = sample_key();
        assert_eq!(key.len(), 48);
        let grouped = group_by_4(&key);
        assert_eq!(grouped.split(' ').count(), 12);
        assert_eq!(check_key_input(&key), KeyInput::Key(grouped.clone()));
        assert_eq!(
            check_key_input(&format!("  {grouped}\n")),
            KeyInput::Key(grouped.clone())
        );
        assert_eq!(
            check_key_input(&grouped.replace(' ', "  ")),
            KeyInput::Key(grouped)
        );
    }

    #[test]
    fn rejects_typos_and_truncation() {
        let key = sample_key();
        let mut typo: Vec<char> = key.chars().collect();
        typo[10] = if typo[10] == 'a' { 'b' } else { 'a' };
        let typo: String = typo.into_iter().collect();
        assert_eq!(check_key_input(&typo), KeyInput::Invalid);
        assert_eq!(check_key_input(&key[..44]), KeyInput::Invalid);
    }

    #[test]
    fn other_text_is_a_phrase() {
        assert_eq!(check_key_input("   "), KeyInput::Empty);
        assert_eq!(
            check_key_input("correct horse battery staple"),
            KeyInput::Phrase("correct horse battery staple".into())
        );
        // `0`, `O`, `I` and `l` aren't base58.
        let not_base58 = "0".repeat(48);
        assert_eq!(
            check_key_input(&not_base58),
            KeyInput::Phrase(not_base58.clone())
        );
    }

    #[test]
    fn backup_states() {
        assert_eq!(backup_of(BackupState::Unknown, false, None), Backup::Off);
        assert_eq!(
            backup_of(BackupState::Unknown, true, None),
            Backup::UpToDate
        );
        assert_eq!(
            backup_of(BackupState::Creating, false, None),
            Backup::Starting
        );
        assert_eq!(
            backup_of(BackupState::Enabled, true, Some((1, 4))),
            Backup::Uploading(25)
        );
        assert_eq!(
            backup_of(BackupState::Enabled, true, Some((4, 4))),
            Backup::UpToDate
        );
    }
}
