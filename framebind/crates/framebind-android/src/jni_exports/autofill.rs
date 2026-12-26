//! The JNI exports of autofill: the hinted fields Android may be told of, and the text its autofill
//! service gives for one. What tells Android that a field was entered or left goes out through
//! `nativeTakeRequest` (`ime::REQUEST_AUTOFILL_ENTER` and its two siblings).

use jni::EnvUnowned;
use jni::objects::{JClass, JIntArray, JString};
use jni::sys::{JNI_FALSE, jboolean, jint, jlong};

use super::{app, guarded, read_utf16, to_jboolean, with_env};
use crate::host::autofill::{FIELD_INTS, MAX_FIELD_INTS};

/// Main thread. Writes the hinted fields that can be filled now to `out`, `FIELD_INTS` numbers each
/// (the `FIELD_*` slots of `host::autofill`: never a text or a length), as many as `out` holds and
/// at most `MAX_AUTOFILL_FIELDS`. How many it wrote: 0 for a handle with no live host, and when Java
/// refuses the write (its exception is cleared).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeAutofillFields<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
    out: JIntArray<'caller>,
) -> jint {
    guarded("nativeAutofillFields", 0, || {
        let Some(mut held) = app(host) else {
            return 0;
        };
        let mut numbers = [0; MAX_FIELD_INTS];
        let mut written = 0;
        let done = with_env(&mut env, |env| {
            let room = out.len(env)?.min(MAX_FIELD_INTS);
            written = held.host.autofill_fields(&mut numbers[..room]);
            out.set_region(env, 0, &numbers[..written * FIELD_INTS])?;
            Ok(true)
        });
        // At most `MAX_AUTOFILL_FIELDS`, so it fits.
        if done { written as jint } else { 0 }
    })
}

/// Main thread. The text the user's autofill service gives for the field `id`, read as UTF-16 and
/// decoded strictly (`Host::autofill`). The copies made here are wiped, on a refusal and on a panic
/// too. True when the field took it, so a frame is wanted; false for a dead handle and for every
/// refusal, which logs nothing.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeAutofill<'caller>(
    env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
    id: jint,
    text: JString<'caller>,
) -> jboolean {
    guarded("nativeAutofill", JNI_FALSE, || {
        let Some(mut held) = app(host) else {
            return JNI_FALSE;
        };
        // SAFETY: this call's env, with no Java call made yet in it, so no exception is pending,
        // and the string Kotlin passed, which is live for the call.
        let Some(units) = (unsafe { read_utf16(env.as_raw(), text.as_raw()) }) else {
            return JNI_FALSE;
        };
        to_jboolean(held.host.autofill(id, &units.0))
    })
}
