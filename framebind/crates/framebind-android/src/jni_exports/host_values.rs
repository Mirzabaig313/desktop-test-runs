//! The JNI half of the host values: the read of `nativeCreate`'s info array, and the exports of
//! the locale, the lifecycle and the accent on later changes. What is read is decoded and
//! checked in `crate::host::values`, which the host tests run.

use jni::objects::{JClass, JObjectArray, JString};
use jni::sys::{JNI_FALSE, jboolean, jint, jlong};
use jni::{Env, EnvUnowned};

use super::{app, guarded, system_locale, to_jboolean};
use crate::host::values::{AccentArgb, INFO_LENGTH, Slot};
use crate::logcat;

/// The slots of `info`, `None` for a null array, one whose length is not [`INFO_LENGTH`] (no
/// element is read then) or a JNI failure (its Java exception cleared). A null element is
/// [`Slot::Absent`]; an element whose text JNI cannot read is [`Slot::Unreadable`]. Kotlin
/// declares the array as `Array<String?>`, a `String[]`, which Java keeps free of other types.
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

/// [`read_info`]'s reads, stopping at the first JNI failure.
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

/// Main thread, from `applyConfig` (a configuration change, the language among them): reads
/// the system locale again (`Locale.getDefault().toLanguageTag()`) and hands it to
/// `Host::locale`, which checks it with `Locale::parse`. A refused tag logs
/// `host_values=Refused part=locale` and changes nothing. A handle with no live host changes
/// nothing. True when the locale changed, so a frame is wanted.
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

/// Main thread, from `onResume` (true) and `onPause` (false): whether the app takes input
/// while shown (`Host::active`). A handle with no live host changes nothing. True when it
/// changed, so a frame is wanted.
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

/// Main thread, from `applyConfig`: the platform's accent pair as two ARGB colours, `has`
/// false when it has none (below Android 12). `Host::system_accent` checks it: a colour that
/// is not opaque logs `host_values=Refused part=accent` and the accent is written as none. A
/// handle with no live host changes nothing. True when it changed, so a frame is wanted.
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
