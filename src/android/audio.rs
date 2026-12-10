//! Voice messages: recording (`AudioRecorder.kt`) and playback
//! (`AudioPlayer.kt`, one clip app-wide). Every JNI call runs in order on one
//! thread, which also polls the player while it plays.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use futures::channel::oneshot;
use jni::JNIEnv;
use jni::objects::{JIntArray, JString, JValue};
use tokio::sync::watch;

use crate::utils::push::{JAVA_VM, find_app_class};

const RECORDER: &str = "dev/piaf/app/AudioRecorder";
const PLAYER: &str = "dev/piaf/app/AudioPlayer";
const POLL: Duration = Duration::from_millis(100);

/// A finished recording (`audio/mp4`, AAC).
pub struct Recording {
    pub bytes: Vec<u8>,
    pub duration_ms: u64,
    /// `getMaxAmplitude` every ~100 ms (0..32767).
    pub amplitudes: Vec<i32>,
}

/// The app's one audio player.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerState {
    /// The clip loaded (a timeline item's key).
    pub key: Option<String>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub playing: bool,
}

enum Cmd {
    StartRecording(oneshot::Sender<bool>),
    StopRecording {
        cancel: bool,
        reply: oneshot::Sender<Option<Recording>>,
    },
    Play {
        key: String,
        bytes: Vec<u8>,
        position_ms: u64,
    },
    Resume(Option<u64>),
    Pause,
    Seek(u64),
    Speed(f32),
}

static STATE: LazyLock<watch::Sender<PlayerState>> =
    LazyLock::new(|| watch::channel(PlayerState::default()).0);

static COMMANDS: LazyLock<Mutex<mpsc::Sender<Cmd>>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("piaf-audio".into())
        .spawn(move || run(rx))
        .expect("audio thread");
    Mutex::new(tx)
});

fn send(cmd: Cmd) {
    let _ = COMMANDS.lock().unwrap().send(cmd);
}

pub fn player_state() -> watch::Receiver<PlayerState> {
    STATE.subscribe()
}

/// Starts recording; `false` without the microphone permission (Android asks
/// for it) or when the recorder failed.
pub async fn start_recording() -> bool {
    let (tx, rx) = oneshot::channel();
    send(Cmd::StartRecording(tx));
    rx.await.unwrap_or(false)
}

/// Stops recording; `None` when cancelled or nothing was recorded.
pub async fn stop_recording(cancel: bool) -> Option<Recording> {
    let (tx, rx) = oneshot::channel();
    send(Cmd::StopRecording { cancel, reply: tx });
    rx.await.ok().flatten()
}

/// Plays `bytes` from `position_ms`, stopping any other clip.
pub fn play(key: String, bytes: Vec<u8>, position_ms: u64) {
    send(Cmd::Play {
        key,
        bytes,
        position_ms,
    });
}

/// Resumes the loaded clip, at `position_ms` when given.
pub fn resume(position_ms: Option<u64>) {
    send(Cmd::Resume(position_ms));
}

pub fn pause() {
    send(Cmd::Pause);
}

pub fn seek(position_ms: u64) {
    send(Cmd::Seek(position_ms));
}

/// The playback speed, app-wide (kept for the next clips).
pub fn set_speed(speed: f32) {
    send(Cmd::Speed(speed));
}

/// Slices in a computed waveform (the bubble draws fewer bars from them).
const WAVEFORM_BINS: i32 = 100;

/// The waveform of a clip sent without one (0..=1024 per slice), decoded on
/// a thread of its own (not the player's: a long clip takes a while).
pub async fn waveform(bytes: Vec<u8>) -> Option<Vec<u16>> {
    let (tx, rx) = oneshot::channel();
    std::thread::spawn(move || {
        let computed = (|| {
            let vm = JAVA_VM.get()?;
            let mut env = vm.attach_current_thread().ok()?;
            env.with_local_frame(8, |env| -> jni::errors::Result<Option<Vec<u16>>> {
                let class = class(env, PLAYER)?;
                let jbytes = env.byte_array_from_slice(&bytes)?;
                let value = env
                    .call_static_method(
                        &class,
                        "waveform",
                        "([BI)[I",
                        &[JValue::Object(&jbytes), JValue::Int(WAVEFORM_BINS)],
                    )?
                    .l()?;
                if value.is_null() {
                    return Ok(None);
                }
                let array = JIntArray::from(value);
                let len = env.get_array_length(&array)? as usize;
                let mut buf = vec![0i32; len];
                env.get_int_array_region(&array, 0, &mut buf)?;
                Ok(Some(
                    buf.into_iter().map(|v| v.clamp(0, 1024) as u16).collect(),
                ))
            })
            .ok()
            .flatten()
        })();
        let _ = tx.send(computed);
    });
    rx.await.ok().flatten()
}

fn run(rx: mpsc::Receiver<Cmd>) {
    let Some(vm) = JAVA_VM.get() else {
        tracing::warn!("audio: no JavaVM");
        return;
    };
    let mut env = match vm.attach_current_thread_permanently() {
        Ok(env) => env,
        Err(e) => {
            tracing::warn!("audio: attach failed: {e}");
            return;
        }
    };
    let mut polling = false;
    loop {
        let cmd = if polling {
            match rx.recv_timeout(POLL) {
                Ok(cmd) => Some(cmd),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(cmd) => Some(cmd),
                Err(_) => return,
            }
        };
        if let Some(cmd) = cmd {
            polling |= handle(&mut env, cmd);
        }
        if polling {
            polling = poll(&mut env);
        }
    }
}

/// Runs `cmd`; `true` when the player should be polled.
fn handle(env: &mut JNIEnv, cmd: Cmd) -> bool {
    match cmd {
        Cmd::StartRecording(reply) => {
            let started = call(env, RECORDER, "start", "()Z", &[], |_, v| v.z()).unwrap_or(false);
            let _ = reply.send(started);
            false
        }
        Cmd::StopRecording { cancel, reply } => {
            let _ = reply.send(stop(env, cancel));
            false
        }
        Cmd::Play {
            key,
            bytes,
            position_ms,
        } => {
            let ok = env
                .with_local_frame(8, |env| -> jni::errors::Result<bool> {
                    let class = class(env, PLAYER)?;
                    let jkey = env.new_string(&key)?;
                    let jbytes = env.byte_array_from_slice(&bytes)?;
                    env.call_static_method(
                        &class,
                        "play",
                        "(Ljava/lang/String;[BI)Z",
                        &[
                            JValue::Object(&jkey),
                            JValue::Object(&jbytes),
                            JValue::Int(position_ms as i32),
                        ],
                    )?
                    .z()
                })
                .unwrap_or_else(|e| {
                    tracing::warn!("AudioPlayer.play failed: {e}");
                    false
                });
            STATE.send_replace(PlayerState {
                key: ok.then_some(key),
                position_ms,
                duration_ms: 0,
                playing: ok,
            });
            ok
        }
        Cmd::Resume(position) => {
            let position = position.map_or(-1, |p| p as i32);
            call(
                env,
                PLAYER,
                "resume",
                "(I)Z",
                &[JValue::Int(position)],
                |_, v| v.z(),
            )
            .unwrap_or(false)
        }
        Cmd::Pause => {
            let _ = call(env, PLAYER, "pause", "()V", &[], |_, v| v.v());
            true
        }
        Cmd::Speed(speed) => {
            let _ = call(
                env,
                PLAYER,
                "setSpeed",
                "(F)V",
                &[JValue::Float(speed)],
                |_, v| v.v(),
            );
            false
        }
        Cmd::Seek(position) => {
            let _ = call(
                env,
                PLAYER,
                "seek",
                "(I)V",
                &[JValue::Int(position as i32)],
                |_, v| v.v(),
            );
            true
        }
    }
}

/// Publishes the player's state; `false` once it stopped playing.
fn poll(env: &mut JNIEnv) -> bool {
    let state = call(env, PLAYER, "state", "()[I", &[], |env, v| {
        let array = JIntArray::from(v.l()?);
        let mut buf = [0i32; 3];
        env.get_int_array_region(&array, 0, &mut buf)?;
        Ok(buf)
    });
    let Some([position, duration, playing]) = state else {
        return false;
    };
    let playing = playing != 0;
    let (position, duration) = (position.max(0) as u64, duration.max(0) as u64);
    STATE.send_modify(|s| {
        s.duration_ms = duration;
        s.playing = playing;
        // Played to the end: back to the start.
        s.position_ms = if crate::utils::media::playback_finished(position, duration, playing) {
            0
        } else {
            position
        };
    });
    playing
}

fn stop(env: &mut JNIEnv, cancel: bool) -> Option<Recording> {
    let path = call(
        env,
        RECORDER,
        "stop",
        "(Z)Ljava/lang/String;",
        &[JValue::Bool(cancel as u8)],
        |env, v| {
            let obj = v.l()?;
            if obj.is_null() {
                return Ok(None);
            }
            Ok(Some(String::from(env.get_string(&JString::from(obj))?)))
        },
    )
    .flatten()?;
    let duration_ms = call(env, RECORDER, "durationMs", "()J", &[], |_, v| v.j())
        .unwrap_or(0)
        .max(0) as u64;
    let amplitudes = call(env, RECORDER, "amplitudes", "()[I", &[], |env, v| {
        let array = JIntArray::from(v.l()?);
        let len = env.get_array_length(&array)? as usize;
        let mut buf = vec![0i32; len];
        env.get_int_array_region(&array, 0, &mut buf)?;
        Ok(buf)
    })
    .unwrap_or_default();
    let bytes = std::fs::read(&path);
    let _ = std::fs::remove_file(&path);
    match bytes {
        Ok(bytes) => Some(Recording {
            bytes,
            duration_ms,
            amplitudes,
        }),
        Err(e) => {
            tracing::warn!("voice recording unreadable: {e}");
            None
        }
    }
}

fn class<'a>(env: &mut JNIEnv<'a>, name: &str) -> jni::errors::Result<jni::objects::JClass<'a>> {
    find_app_class(env, name).ok_or(jni::errors::Error::NullPtr("app class"))
}

/// Calls a static method of `class_name` in a local frame; `read` converts
/// its result. `None` (logged) on failure.
fn call<T>(
    env: &mut JNIEnv,
    class_name: &str,
    method: &str,
    sig: &str,
    args: &[JValue],
    read: impl FnOnce(&mut JNIEnv, jni::objects::JValueOwned) -> jni::errors::Result<T>,
) -> Option<T> {
    env.with_local_frame(8, |env| -> jni::errors::Result<T> {
        let class = class(env, class_name)?;
        let value = env.call_static_method(&class, method, sig, args)?;
        read(env, value)
    })
    .map_err(|e| tracing::warn!("{class_name}.{method} failed: {e}"))
    .ok()
}
