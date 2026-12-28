//! The JNI export of the soft keyboard's inset.

use jni::EnvUnowned;
use jni::objects::JClass;
use jni::sys::{JNI_FALSE, jboolean, jint, jlong};

use super::{app, guarded, to_jboolean};

/// Main thread, after `nativeInsets` on every insets change. `px` is the bottom of
/// `WindowInsets.Type.ime()` in physical px, 0 while no keyboard is shown. True when a frame is
/// wanted.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeKeyboardInset<'caller>(
    _env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
    px: jint,
) -> jboolean {
    guarded("nativeKeyboardInset", JNI_FALSE, || {
        to_jboolean(
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.keyboard_inset(px)),
        )
    })
}
