//! The system share sheet (`ShareSheet.kt`).

use jni::JNIEnv;
use jni::objects::{JClass, JValue};

use crate::utils::push::with_app_class;

const SHARE_SHEET: &str = "dev/piaf/app/ShareSheet";

/// Calls `ShareSheet.<method>(name, mime, bytes)`.
fn call_with_file(
    env: &mut JNIEnv,
    class: &JClass,
    method: &str,
    (name, mime, bytes): (&str, &str, &[u8]),
) -> jni::errors::Result<()> {
    let name = env.new_string(name)?;
    let mime = env.new_string(mime)?;
    let bytes = env.byte_array_from_slice(bytes)?;
    env.call_static_method(
        class,
        method,
        "(Ljava/lang/String;Ljava/lang/String;[B)V",
        &[
            JValue::Object(&name),
            JValue::Object(&mime),
            JValue::Object(&bytes),
        ],
    )?;
    Ok(())
}

fn log_failure(method: &str, result: jni::errors::Result<()>) {
    if let Err(e) = result {
        tracing::warn!("ShareSheet.{method} failed: {e}");
    }
}

/// Shares `bytes` as a file named `name` of type `mime`.
pub fn share_file(name: &str, mime: &str, bytes: &[u8]) {
    let result = with_app_class(SHARE_SHEET, |env, class| {
        call_with_file(env, class, "share", (name, mime, bytes))
    });
    log_failure("share", result);
}

/// Opens `bytes`, a file named `name` of type `mime`, in the app the system
/// picks for it (a video player…).
pub fn open_file(name: &str, mime: &str, bytes: &[u8]) {
    let result = with_app_class(SHARE_SHEET, |env, class| {
        call_with_file(env, class, "open", (name, mime, bytes))
    });
    log_failure("open", result);
}

/// Shares several files (name, mime, bytes) in one share sheet: they are
/// staged one by one, then offered together.
pub fn share_files(files: Vec<(String, String, Vec<u8>)>) {
    let result = with_app_class(SHARE_SHEET, |env, class| {
        env.call_static_method(class, "begin", "()V", &[])?;
        for (name, mime, bytes) in &files {
            call_with_file(env, class, "add", (name, mime, bytes))?;
        }
        env.call_static_method(class, "finish", "()V", &[])?;
        Ok(())
    });
    log_failure("share_files", result);
}

/// Shares `text` (plain text) through the system share sheet.
pub fn share_text(text: &str) {
    let result = with_app_class(SHARE_SHEET, |env, class| {
        let text = env.new_string(text)?;
        env.call_static_method(
            class,
            "shareText",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&text)],
        )?;
        Ok(())
    });
    log_failure("shareText", result);
}
