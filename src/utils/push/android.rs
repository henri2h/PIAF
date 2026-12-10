//! JNI side of push: the JVM handles, calls into Kotlin's `PushReceiver`.

use std::sync::OnceLock;

use matrix_sdk::Client;
use matrix_sdk::ruma::exports::serde_json;

use super::payload::get_read_rooms;

pub static JAVA_VM: OnceLock<jni::JavaVM> = OnceLock::new();
pub static ANDROID_APP_CONTEXT: OnceLock<jni::objects::GlobalRef> = OnceLock::new();
/// The app's ClassLoader, cached at startup.
///
/// `JNIEnv::find_class` uses the *calling thread's* context ClassLoader.
/// On plain background (tokio) threads that context is the system ClassLoader,
/// which can't see app DEX classes.  We cache the Application ClassLoader here
/// and use it explicitly whenever we need to look up `dev.piaf.app.*` classes
/// from a non-main thread.
pub static APP_CLASS_LOADER: OnceLock<jni::objects::GlobalRef> = OnceLock::new();

/// Look up an app class using the cached Application ClassLoader.
///
/// `JNIEnv::find_class` on a bare background thread uses the system ClassLoader
/// and cannot see DEX classes.  This helper uses the ClassLoader stored in
/// `APP_CLASS_LOADER` (set during `android_main`) which can resolve all app classes.
pub(crate) fn find_app_class<'a>(
    env: &mut jni::JNIEnv<'a>,
    class_name: &str,
) -> Option<jni::objects::JClass<'a>> {
    // Dots in the class name (loadClass style); slashes for find_class.
    // The ClassLoader.loadClass API uses dots.
    let dotted = class_name.replace('/', ".");
    let loader = APP_CLASS_LOADER.get()?;
    let name_jstr = env.new_string(&dotted).ok()?;
    let cls_obj = env
        .call_method(
            loader.as_obj(),
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[(&name_jstr).into()],
        )
        .and_then(|v| v.l())
        .ok()?;
    if cls_obj.is_null() {
        return None;
    }
    Some(jni::objects::JClass::from(cls_obj))
}

/// Runs `f` with this thread's JNI env and the app class `class_name`
/// (`dev/piaf/app/ShareSheet`); `Err` when the JVM or the class is missing.
pub(crate) fn with_app_class<T>(
    class_name: &str,
    f: impl FnOnce(&mut jni::JNIEnv<'_>, &jni::objects::JClass<'_>) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    let vm = JAVA_VM.get().ok_or(jni::errors::Error::NullPtr("JavaVM"))?;
    let mut env = vm.attach_current_thread()?;
    let class =
        find_app_class(&mut env, class_name).ok_or(jni::errors::Error::NullPtr("app class"))?;
    f(&mut env, &class)
}

/// Called after every sync batch on Android: checks the active account's
/// notified rooms (stored in Kotlin SharedPreferences) and cancels the
/// notifications of rooms read since — including on a different device.
///
/// Flow (no re-entrant block_on):
///   1. JNI call → Kotlin `getNotifiedRoomsJson` (reads SharedPrefs, no Rust call-back)
///   2. `get_read_rooms` runs in native async context
///   3. JNI call → Kotlin `cancelNotificationsForRooms` (NotificationManager + SharedPrefs cleanup)
pub async fn cancel_read_notifications_after_sync(client: &Client) {
    cancel_read_notifications(client).await;
}

async fn cancel_read_notifications(client: &Client) -> Option<()> {
    let (account, _) = crate::utils::matrix::ACCOUNT.get()?;
    // Step 1: ask Kotlin for the notified rooms: [{account, roomId, ts}].
    // JNI blocks: off the async worker, which would stall every task queued on it.
    let notified_json: String = tokio::task::block_in_place(|| {
        with_push_receiver(|env, cls, ctx| {
            let obj = env
                .call_static_method(
                    cls,
                    "getNotifiedRoomsJson",
                    "(Landroid/content/Context;)Ljava/lang/String;",
                    &[ctx.into()],
                )
                .and_then(|v| v.l())
                .ok()
                .filter(|obj| !obj.is_null())?;
            env.get_string(&jni::objects::JString::from(obj))
                .ok()
                .map(String::from)
        })
    })?;

    // Step 2: which of them were read since — pure Rust, no JNI.
    let arr: Vec<serde_json::Value> = serde_json::from_str(&notified_json).ok()?;
    let entries: Vec<(String, u64)> = arr
        .into_iter()
        .filter(|v| v.get("account").and_then(|a| a.as_str()) == Some(account.as_str()))
        .filter_map(|v| {
            let room_id = v.get("roomId")?.as_str()?.to_string();
            let ts = v.get("ts")?.as_u64().unwrap_or(0);
            Some((room_id, ts))
        })
        .collect();
    if entries.is_empty() {
        return None;
    }
    let read_rooms = get_read_rooms(client, entries).await;
    if read_rooms.is_empty() {
        return None;
    }
    let read_json = serde_json::to_string(&read_rooms).ok()?;

    // Step 3: Kotlin cancels their notifications and cleans up SharedPrefs.
    tokio::task::block_in_place(|| {
        with_push_receiver(|env, cls, ctx| {
            let account = env.new_string(account).ok()?;
            let jstr = env.new_string(&read_json).ok()?;
            env.call_static_method(
                cls,
                "cancelNotificationsForRooms",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)V",
                &[ctx.into(), (&account).into(), (&jstr).into()],
            )
            .ok()
            .map(|_| ())
        })
    })
}

/// Registers each account's UnifiedPush instance (Kotlin `Accounts`): a new
/// account gets its endpoint without waiting for the next launch. Runs on a
/// tokio worker of the multi-thread runtime: the JNI call blocks, so tokio is
/// told (a blocked worker would stall every task queued on it).
pub fn register_accounts_push() {
    tokio::task::block_in_place(|| {
        with_push_receiver(|env, cls, ctx| {
            env.call_static_method(
                cls,
                "registerAccounts",
                "(Landroid/content/Context;)V",
                &[ctx.into()],
            )
            .ok()
            .map(|_| ())
        })
    });
}

/// An event of the background sync (no push distributor) to show as a pushed
/// one: Kotlin `PushReceiver.notifyFromSync` queues it on the push thread.
/// Blocks: call from a blocking thread.
pub fn notify_from_sync(account: &str, room_id: &str, event_id: &str) {
    with_push_receiver(|env, cls, ctx| {
        let account = env.new_string(account).ok()?;
        let room_id = env.new_string(room_id).ok()?;
        let event_id = env.new_string(event_id).ok()?;
        env.call_static_method(
            cls,
            "notifyFromSync",
            "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            &[
                ctx.into(),
                (&account).into(),
                (&room_id).into(),
                (&event_id).into(),
            ],
        )
        .ok()
        .map(|_| ())
    });
}

/// Runs `f` on this thread attached to the JVM, with Kotlin's `PushReceiver`
/// class and the app context.
fn with_push_receiver<T>(
    f: impl FnOnce(&mut jni::JNIEnv, &jni::objects::JClass, &jni::objects::JObject) -> Option<T>,
) -> Option<T> {
    let vm = JAVA_VM.get()?;
    let ctx = ANDROID_APP_CONTEXT.get()?;
    let mut env = vm.attach_current_thread().ok()?;
    let cls = find_app_class(&mut env, "dev/piaf/app/PushReceiver")?;
    f(&mut env, &cls, ctx.as_obj())
}
