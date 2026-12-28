//! The JNI half of the host values. `crate::host::values` checks what is read here.

use jni::objects::{JClass, JObjectArray, JString};
use jni::sys::{JNI_FALSE, jboolean, jint, jlong};
use jni::{Env, EnvUnowned};

use super::{app, guarded, system_locale, to_jboolean};
use crate::host::values::{AccentArgb, INFO_LENGTH, Slot};
use crate::logcat;

/// The slots of `info`. `None` for a null array, one of another length, or a JNI failure, whose
/// exception is cleared.
pub(super) fn read_info(
    env: &mut Env<'_>,
    info: &JObjectArray<'_, JString<'_>>,
) -> Option<Vec<Slot>> {
    let slots = read_slots(env, info);
    if env.exception_check() {
        env.exception_clear();
    }
    slots.ok().flatten()
}

/// Stops at the first JNI failure.
fn read_slots(
    env: &mut Env<'_>,
    info: &JObjectArray<'_, JString<'_>>,
) -> jni::errors::Result<Option<Vec<Slot>>> {
    if info.is_null() || info.len(env)? != INFO_LENGTH {
        return Ok(None);
    }
    let mut slots = Vec::with_capacity(INFO_LENGTH);
    for i in 0..INFO_LENGTH {
        let element = info.get_element(env, i)?;
        if element.is_null() {
            slots.push(Slot::Absent);
            continue;
        }
        let text = element.try_to_string(env);
        if env.exception_check() {
            env.exception_clear();
        }
        slots.push(text.map_or(Slot::Unreadable, Slot::Text));
    }
    Ok(Some(slots))
}

/// Main thread, on every configuration change: reads the system locale again. True when a frame is
/// wanted.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeLocale<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
) -> jboolean {
    guarded("nativeLocale", JNI_FALSE, || {
        let Some(mut held) = app(host) else {
            return JNI_FALSE;
        };
        let read = env
            .with_env_no_catch(|env| -> jni::errors::Result<_> { Ok(system_locale(env)) })
            .into_outcome();
        let jni::Outcome::Ok(tag) = read else {
            return JNI_FALSE;
        };
        to_jboolean(held.host.locale(tag.as_deref(), &logcat::error))
    })
}

/// Main thread, from `onResume` (true) and `onPause` (false). True when a frame is wanted.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeActive<'caller>(
    _env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
    active: jboolean,
) -> jboolean {
    guarded("nativeActive", JNI_FALSE, || {
        to_jboolean(
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.active(active)),
        )
    })
}

/// Main thread, on every configuration change: the platform's accent pair in ARGB. `has` is false
/// below Android 12. True when a frame is wanted.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeSystemAccent<'caller>(
    _env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
    light: jint,
    dark: jint,
    has: jboolean,
) -> jboolean {
    guarded("nativeSystemAccent", JNI_FALSE, || {
        let argb = AccentArgb { light, dark, has };
        to_jboolean(
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.system_accent(argb, &logcat::error)),
        )
    })
}
