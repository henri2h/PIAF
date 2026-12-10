//! JNI for the background connection (`BackgroundSyncService.kt`): without a
//! push distributor, a foreground service keeps the sync running and its
//! messages notify (`utils::push::sync_notify`).

use std::sync::atomic::Ordering;

use jni::JNIEnv;
use jni::objects::{JClass, JObject, JString};
use jni::sys::jboolean;

use crate::utils::push::sync_notify::BACKGROUND_SYNC;

/// Starts the client and its sync in this process if nothing did yet (a
/// process started for the service has no activity), and turns on sync
/// notifications. Returns at once: the restore runs on tokio.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_dev_piaf_app_PushReceiver_00024NativeBridge_nativeStartBackgroundSync(
    mut env: JNIEnv,
    _class: JClass,
    context: JObject,
    data_dir: JString,
) {
    crate::logging::init();
    let Ok(vm) = env.get_java_vm() else {
        return;
    };
    let (vm, context_ptr) = (vm.get_java_vm_pointer().cast(), context.as_raw().cast());
    super::init_tls_verifier_raw(vm, context_ptr);
    super::cache_jni_globals_raw(vm, context_ptr);
    let Ok(data_dir) = env.get_string(&data_dir).map(String::from) else {
        return;
    };
    BACKGROUND_SYNC.store(true, Ordering::Relaxed);
    tracing::info!("background connection on");
    let _rt = super::runtime().enter();
    // A no-op when the activity (or an earlier start) already ran it.
    crate::app::state::init(std::path::PathBuf::from(data_dir));
}

/// A push distributor is back: pushes notify again, not the sync.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_dev_piaf_app_PushReceiver_00024NativeBridge_nativeStopBackgroundSync(
    _env: JNIEnv,
    _class: JClass,
) {
    BACKGROUND_SYNC.store(false, Ordering::Relaxed);
}

/// The activity is on screen (`onStart`) or not (`onStop`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_dev_piaf_app_PushReceiver_00024NativeBridge_nativeSetAppVisible(
    _env: JNIEnv,
    _class: JClass,
    visible: jboolean,
) {
    crate::APP_FOCUSED.store(visible != 0, Ordering::Relaxed);
}
