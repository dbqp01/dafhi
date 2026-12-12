//! Android `dataSync` foreground service bridge: keeps a LAN sync transfer
//! alive with the screen off or the WebView destroyed. The Kotlin side lives in
//! `scripts/patch-android-project.mjs` (SyncForegroundService.kt).

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use jni::objects::{GlobalRef, JClass, JObject, JValue};
use jni::sys::{jboolean, jclass, jint};
use jni::{JNIEnv, JavaVM};

use crate::models::SyncProgress;

const SERVICE_CLASS_DOT: &str = "com.dbqp01.dafhi.SyncForegroundService";
const UPDATE_METHOD_SIG: &str =
    "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;IZ)V";
const STOP_METHOD_SIG: &str = "(Landroid/content/Context;)V";
/// `sync-progress` fires every ~120 ms; the notification does not need that.
const PUSH_INTERVAL: Duration = Duration::from_secs(1);

static SERVICE_CLASS_REF: OnceLock<GlobalRef> = OnceLock::new();
static LAST_PUSH: Mutex<Option<Instant>> = Mutex::new(None);

/// Mirrors the sync state into the foreground-service notification. Called from
/// `emit_sync_progress`, which every sync path reaches (done, error, cancel).
pub fn on_progress(progress: &SyncProgress) {
    if !progress.running {
        stop();
        return;
    }

    let now = Instant::now();
    match LAST_PUSH.lock() {
        Ok(mut last) => {
            if last.is_some_and(|at| now.duration_since(at) < PUSH_INTERVAL) {
                return;
            }
            *last = Some(now);
        }
        Err(_) => return,
    }

    let (title, text, percent, indeterminate) = notification_text(progress);
    if let Err(err) = call_update(&title, &text, percent, indeterminate) {
        log::warn!("[SyncForeground] update failed: {err}");
    }
}

pub fn stop() {
    if let Err(err) = call_stop() {
        log::warn!("[SyncForeground] stop failed: {err}");
    }
}

fn notification_text(progress: &SyncProgress) -> (&'static str, String, i32, bool) {
    let title = "Sincronizando música";
    match progress.stage.as_str() {
        "connecting" => (title, "Conectando con el PC…".to_string(), 0, true),
        "comparing" => (
            title,
            format!("Comparando {} canciones…", progress.total_files),
            0,
            true,
        ),
        "applying" => (title, "Aplicando cambios…".to_string(), 100, true),
        _ => {
            let percent = if progress.total_files > 0 {
                (progress.completed_files.saturating_mul(100) / progress.total_files) as i32
            } else {
                0
            };
            (
                title,
                format!(
                    "{}/{} · {:.1} MB/s",
                    progress.completed_files,
                    progress.total_files,
                    progress.bytes_per_sec / 1_000_000.0
                ),
                percent,
                false,
            )
        }
    }
}

fn call_update(title: &str, text: &str, progress: i32, indeterminate: bool) -> Result<(), String> {
    with_service(|env, context_obj, cls| {
        let title_j = env
            .new_string(title)
            .map_err(|e| format!("new_string(title): {e}"))?;
        let text_j = env
            .new_string(text)
            .map_err(|e| format!("new_string(text): {e}"))?;
        env.call_static_method(
            &cls,
            "updateSyncFromRust",
            UPDATE_METHOD_SIG,
            &[
                JValue::Object(context_obj),
                JValue::Object(&title_j),
                JValue::Object(&text_j),
                JValue::Int(progress as jint),
                JValue::Bool(indeterminate as jboolean),
            ],
        )
        .map_err(|e| format!("call_static_method(updateSyncFromRust): {e}"))?;
        Ok(())
    })
}

fn call_stop() -> Result<(), String> {
    with_service(|env, context_obj, cls| {
        env.call_static_method(
            &cls,
            "stopSyncFromRust",
            STOP_METHOD_SIG,
            &[JValue::Object(context_obj)],
        )
        .map_err(|e| format!("call_static_method(stopSyncFromRust): {e}"))?;
        Ok(())
    })
}

fn with_service(
    f: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>, JClass<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let ctx = ndk_context::android_context();
    let vm_ptr = ctx.vm();
    let context_ptr = ctx.context();
    if vm_ptr.is_null() || context_ptr.is_null() {
        return Err("ndk_context not initialized".to_string());
    }
    let vm = unsafe { JavaVM::from_raw(vm_ptr.cast()) }
        .map_err(|e| format!("JavaVM::from_raw failed: {e}"))?;
    let mut env = vm
        .attach_current_thread()
        .map_err(|e| format!("attach_current_thread failed: {e}"))?;
    let context_obj = unsafe { JObject::from_raw(context_ptr.cast()) };

    let result = (|| {
        let cls_ref = get_or_load_service_class(&mut env, &context_obj)?;
        let cls = unsafe { JClass::from_raw(cls_ref.as_raw() as jclass) };
        f(&mut env, &context_obj, cls)
    })();

    if result.is_err() {
        clear_jni_exception(&mut env);
    }
    result
}

/// App classes are invisible to `FindClass` on native background threads; go
/// through the app `Context`'s ClassLoader and cache a `GlobalRef`.
fn get_or_load_service_class<'a>(
    env: &mut JNIEnv<'a>,
    context_obj: &JObject<'a>,
) -> Result<&'static GlobalRef, String> {
    if let Some(cached) = SERVICE_CLASS_REF.get() {
        return Ok(cached);
    }

    let class_loader = env
        .call_method(
            context_obj,
            "getClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )
        .and_then(|v| v.l())
        .map_err(|e| format!("getClassLoader failed: {e}"))?;

    let class_name = env
        .new_string(SERVICE_CLASS_DOT)
        .map_err(|e| format!("new_string(class_name): {e}"))?;

    let loaded_cls = env
        .call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        )
        .and_then(|v| v.l())
        .map_err(|e| format!("loadClass({SERVICE_CLASS_DOT}) failed: {e}"))?;

    let global = env
        .new_global_ref(loaded_cls)
        .map_err(|e| format!("new_global_ref failed: {e}"))?;

    let _ = SERVICE_CLASS_REF.set(global);
    SERVICE_CLASS_REF
        .get()
        .ok_or_else(|| "Failed to retrieve cached service class".to_string())
}

fn clear_jni_exception(env: &mut JNIEnv<'_>) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
}

/// JNI callback from the notification's "Detener" action.
#[no_mangle]
pub extern "system" fn Java_com_dbqp01_dafhi_SyncForegroundService_nativeOnCancel(
    _env: JNIEnv,
    _class: JClass,
) {
    crate::cancel_sync_client_from_native();
}
