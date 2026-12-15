//! The app as an Android library: `framebind-android` hosts it, and this library, which links
//! the host and so exports its JNI entry points, is what the app's `MainActivity` loads.
//!
//! `app!` names the root view and installs the `ZeroOnFree` allocator, so memory the app frees
//! is zeroed first and no secret stays in freed memory.

framebind_android::app!(|| framebind_android::AppConfig::new({{crate_snake}}::app));
