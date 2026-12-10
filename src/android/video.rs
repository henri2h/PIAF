//! Streaming video player (`VideoActivity.kt`).

use jni::objects::{JByteArray, JObject, JValue};

use crate::utils::push::with_app_class;

const VIDEO_ACTIVITY: &str = "dev/piaf/app/VideoActivity";

/// Calls `VideoActivity.<method>(url, token)` (`signature` gives its return
/// type) and returns what it returned.
fn call<'local>(
    env: &mut jni::JNIEnv<'local>,
    class: &jni::objects::JClass,
    method: &str,
    signature: &str,
    url: &str,
    token: Option<&str>,
) -> jni::errors::Result<jni::objects::JValueOwned<'local>> {
    let url = env.new_string(url)?;
    let token = match token {
        Some(t) => JObject::from(env.new_string(t)?),
        None => JObject::null(),
    };
    env.call_static_method(
        class,
        method,
        signature,
        &[JValue::Object(&url), JValue::Object(&token)],
    )
}

/// Starts the player on `url`, with a bearer `token` when given. Blocking.
pub fn play(url: &str, token: Option<&str>) {
    let result = with_app_class(VIDEO_ACTIVITY, |env, class| {
        call(
            env,
            class,
            "play",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            url,
            token,
        )?;
        Ok(())
    });
    if let Err(e) = result {
        tracing::warn!("VideoActivity.play failed: {e}");
    }
}

/// A JPEG of the video's first frame at `url` (bearer `token` when given),
/// read by Android from the stream. Blocking: run off the UI thread.
pub fn frame(url: &str, token: Option<&str>) -> Option<Vec<u8>> {
    let result = with_app_class(VIDEO_ACTIVITY, |env, class| {
        let obj = call(
            env,
            class,
            "frame",
            "(Ljava/lang/String;Ljava/lang/String;)[B",
            url,
            token,
        )?
        .l()?;
        if obj.is_null() {
            return Ok(None);
        }
        Ok(Some(env.convert_byte_array(JByteArray::from(obj))?))
    });
    result.unwrap_or_else(|e| {
        tracing::warn!("VideoActivity.frame failed: {e}");
        None
    })
}
