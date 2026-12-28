//! The JNI exports of autofill: the hinted fields, and the text the autofill service gives for one.

use jni::EnvUnowned;
use jni::objects::{JClass, JIntArray, JString};
use jni::sys::{JNI_FALSE, jboolean, jint, jlong};

use super::{app, guarded, read_utf16, to_jboolean, with_env};
use crate::host::autofill::{FIELD_INTS, MAX_FIELD_INTS};

/// Main thread. Writes the hinted fields that can be filled now to `out` and returns how many. Each
/// takes `FIELD_INTS` numbers, which say nothing about its text.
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

/// Main thread. The autofill service's text for the field `id`. The copies made here are wiped.
/// True when the field took it. A refusal logs nothing.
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
        // SAFETY: this call's env, with no exception pending as no JNI call was made yet, and the
        // string Kotlin passed.
        let Some(units) = (unsafe { read_utf16(env.as_raw(), text.as_raw()) }) else {
            return JNI_FALSE;
        };
        to_jboolean(held.host.autofill(id, &units.0))
    })
}
