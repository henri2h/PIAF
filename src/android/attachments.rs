//! The composer's attachment picker (`AttachmentPicker.kt`): gallery, camera
//! or file; the picked file comes back over JNI.

use std::sync::Mutex;

use futures::channel::oneshot;
use jni::JNIEnv;
use jni::objects::{JByteArray, JClass, JString, JValue};

use crate::utils::media::{AttachSource, PickedFile};
use crate::utils::push::with_app_class;

/// The pick in progress: answered (or dropped by a newer pick) once.
static PENDING: Mutex<Option<oneshot::Sender<Option<PickedFile>>>> = Mutex::new(None);

fn answer(file: Option<PickedFile>) {
    match PENDING.lock().unwrap().take() {
        Some(tx) => {
            if tx.send(file).is_err() {
                tracing::warn!("attachment picked, but nothing is waiting for it anymore");
            }
        }
        // The app restarted while the picker was open: the room is unknown.
        None if file.is_some() => tracing::warn!("attachment picked with no pick in progress"),
        None => {}
    }
}

/// Opens the picker; `None` when cancelled or unreadable.
pub async fn pick(source: AttachSource) -> Option<PickedFile> {
    let (tx, rx) = oneshot::channel();
    *PENDING.lock().unwrap() = Some(tx);
    let kind = match source {
        AttachSource::Gallery => 0,
        AttachSource::Camera => 1,
        AttachSource::File => 2,
    };
    let result = with_app_class("dev/piaf/app/AttachmentPicker", |env, class| {
        env.call_static_method(class, "pick", "(I)V", &[JValue::Int(kind)])?;
        Ok(())
    });
    if let Err(e) = result {
        tracing::warn!("AttachmentPicker.pick failed: {e}");
        answer(None);
    }
    rx.await.ok().flatten()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_dev_piaf_app_AttachmentPicker_nativePicked(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    mime: JString,
    bytes: JByteArray,
) {
    answer(read_file(&mut env, &name, &mime, &bytes));
}

/// A file handed over from Kotlin: its name, MIME type and bytes (an unknown
/// type as `application/octet-stream`). `None` if a value can't be read.
pub(super) fn read_file(
    env: &mut JNIEnv,
    name: &JString,
    mime: &JString,
    bytes: &JByteArray,
) -> Option<PickedFile> {
    let name: String = env.get_string(name).ok()?.into();
    let mime: String = env.get_string(mime).ok()?.into();
    let bytes = env.convert_byte_array(bytes).ok()?;
    Some(PickedFile {
        file_name: name,
        mime: mime.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM),
        bytes,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_dev_piaf_app_AttachmentPicker_nativeCancelled(_env: JNIEnv, _class: JClass) {
    answer(None);
}
