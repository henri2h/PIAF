//! Content other apps share to us (`ShareReceiver.kt`): the text, then each
//! file, then done; see `utils::share_intent`.

use jni::JNIEnv;
use jni::objects::{JByteArray, JClass, JString};

use crate::utils::media::PickedFile;
use crate::utils::share_intent;

#[unsafe(no_mangle)]
pub extern "C" fn Java_dev_piaf_app_ShareReceiver_nativeShareBegin(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
) {
    let text = (!text.is_null())
        .then(|| env.get_string(&text).ok().map(String::from))
        .flatten()
        .filter(|t| !t.trim().is_empty());
    share_intent::begin(text);
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_dev_piaf_app_ShareReceiver_nativeShareFile(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    mime: JString,
    bytes: JByteArray,
) {
    let file = (|| {
        let name: String = env.get_string(&name).ok()?.into();
        let mime: String = env.get_string(&mime).ok()?.into();
        let bytes = env.convert_byte_array(&bytes).ok()?;
        Some(PickedFile {
            file_name: name,
            mime: mime.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM),
            bytes,
        })
    })();
    match file {
        Some(file) => share_intent::add_file(file),
        None => tracing::warn!("share: a shared file could not be read"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_dev_piaf_app_ShareReceiver_nativeShareDone(_env: JNIEnv, _class: JClass) {
    share_intent::finish();
}
