//! The JNI exports of flings run by the platform's scroller.

use jni::EnvUnowned;
use jni::objects::{JClass, JFloatArray};
use jni::sys::{JNI_FALSE, jboolean, jint, jlong};

use super::{app, guarded, to_jboolean, with_env};
use crate::host::fling::{MAX_SAMPLE_FLOATS, fling_sample_floats};

/// The platform's fling limits, `ViewConfiguration`'s scaled minimum and maximum fling velocity in
/// px/s. Called with every configuration, after `nativeConfig`. True when a frame is wanted.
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
        // Any limits are safe: `App::set_fling_config` replaces bad ones with its defaults.
        to_jboolean(
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.fling_config(enabled, min_px, max_px)),
        )
    })
}

/// One frame's reports, before `nativeFrame` and only while a scroller runs: `count` entries as in
/// `Host::fling_samples`. Copied to the stack, so nothing is allocated.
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
        let Some(mut held) = app(host) else {
            return;
        };
        let app = &mut *held;
        let mut floats = [0.0_f32; MAX_SAMPLE_FLOATS];
        let mut n = 0;
        // A null array or a Java exception, which is cleared, reads nothing.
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
