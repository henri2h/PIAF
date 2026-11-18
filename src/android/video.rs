//! Streaming video player (`VideoActivity.kt`).

use jni::objects::{JByteArray, JObject, JValue};

use crate::utils::push::{JAVA_VM, find_app_class};

/// Starts the player on `url`, with a bearer `token` when given. Blocking.
pub fn play(url: &str, token: Option<&str>) {
    let result = (|| -> jni::errors::Result<()> {
        let vm = JAVA_VM.get().ok_or(jni::errors::Error::NullPtr("JavaVM"))?;
        let mut env = vm.attach_current_thread()?;
        let class = find_app_class(&mut env, "dev/piaf/app/VideoActivity")
            .ok_or(jni::errors::Error::NullPtr("VideoActivity"))?;
        let url = env.new_string(url)?;
        let token = match token {
            Some(t) => JObject::from(env.new_string(t)?),
            None => JObject::null(),
        };
        env.call_static_method(
            &class,
            "play",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(&url), JValue::Object(&token)],
        )?;
        Ok(())
    })();
    if let Err(e) = result {
        tracing::warn!("VideoActivity.play failed: {e}");
    }
}

/// A JPEG of the video's first frame at `url` (bearer `token` when given),
/// read by Android from the stream. Blocking: run off the UI thread.
pub fn frame(url: &str, token: Option<&str>) -> Option<Vec<u8>> {
    let result = (|| -> jni::errors::Result<Option<Vec<u8>>> {
        let vm = JAVA_VM.get().ok_or(jni::errors::Error::NullPtr("JavaVM"))?;
        let mut env = vm.attach_current_thread()?;
        let class = find_app_class(&mut env, "dev/piaf/app/VideoActivity")
            .ok_or(jni::errors::Error::NullPtr("VideoActivity"))?;
        let url = env.new_string(url)?;
        let token = match token {
            Some(t) => JObject::from(env.new_string(t)?),
            None => JObject::null(),
        };
        let obj = env
            .call_static_method(
                &class,
                "frame",
                "(Ljava/lang/String;Ljava/lang/String;)[B",
                &[JValue::Object(&url), JValue::Object(&token)],
            )?
            .l()?;
        if obj.is_null() {
            return Ok(None);
        }
        Ok(Some(env.convert_byte_array(JByteArray::from(obj))?))
    })();
    result.unwrap_or_else(|e| {
        tracing::warn!("VideoActivity.frame failed: {e}");
        None
    })
}
