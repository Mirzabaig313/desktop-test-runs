//! The JNI exports of host-run flings (D-ANIM-06): the platform's fling limits, and each
//! frame's reports on the flings Kotlin's scrollers run. The requests that start and stop them
//! go out through `nativeTakeRequest` (`ime::REQUEST_FLING_START`, `REQUEST_FLING_STOP`).

use jni::EnvUnowned;
use jni::objects::{JClass, JFloatArray};
use jni::sys::{JNI_FALSE, jboolean, jint, jlong};

use super::{app, guarded, to_jboolean, with_env};
use crate::host::fling::{MAX_SAMPLE_FLOATS, fling_sample_floats};

/// The platform's fling limits, `ViewConfiguration`'s scaled minimum and maximum fling
/// velocity in px/s, and whether this host runs flings with the platform's scroller. Called
/// with every configuration, after `nativeConfig` (see `Host::fling_config`). True when they
/// changed, so a frame is wanted.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeFlingConfig<'caller>(
    _env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
    enabled: jboolean,
    min_px: jint,
    max_px: jint,
) -> jboolean {
    guarded("nativeFlingConfig", JNI_FALSE, || {
        // Any limits are safe: the app replaces bad ones with its defaults
        // (`App::set_fling_config`).
        to_jboolean(
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.fling_config(enabled, min_px, max_px)),
        )
    })
}

/// One frame's reports, in `doFrame` before `nativeFrame` and only while a scroller runs:
/// `count` entries of `[id, travelled px, speed px/s, state]` at the start of `data` (see
/// `Host::fling_samples`), for the frame at `frame_time_nanos`. At most eight entries are read,
/// and no more than `data` holds, with one copy into a stack array: nothing on the heap.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeFlingSamples<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
    frame_time_nanos: jlong,
    data: JFloatArray<'caller>,
    count: jint,
) {
    guarded("nativeFlingSamples", (), || {
        // `Host::fling_samples` checks every value.
        let Some(mut held) = app(host) else {
            return;
        };
        let app = &mut *held;
        let mut floats = [0.0_f32; MAX_SAMPLE_FLOATS];
        let mut n = 0;
        // A null array or a Java exception (cleared) reads nothing, and no report is given.
        let read = with_env(&mut env, |env| {
            n = fling_sample_floats(data.len(env)?, count);
            data.get_region(env, 0, &mut floats[..n])?;
            Ok(true)
        });
        if read {
            app.host.fling_samples(frame_time_nanos, &floats[..n]);
        }
    });
}
