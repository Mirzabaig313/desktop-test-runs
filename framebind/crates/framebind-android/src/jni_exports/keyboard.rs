//! The JNI export of the soft keyboard's inset, which the window's insets listener sends beside
//! `nativeInsets`.

use jni::EnvUnowned;
use jni::objects::JClass;
use jni::sys::{JNI_FALSE, jboolean, jint, jlong};

use super::{app, guarded, to_jboolean};

/// Main thread. The height the soft keyboard covers at the window's bottom edge, in physical px
/// (`WindowInsets.Type.ime()`'s bottom; 0 while none is shown), sent after `nativeInsets` with
/// every insets change. `Host::keyboard_inset` checks it: a negative inset is 0 and a huge one is
/// capped. A handle with no live host changes nothing. True when it changed, so a frame is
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
