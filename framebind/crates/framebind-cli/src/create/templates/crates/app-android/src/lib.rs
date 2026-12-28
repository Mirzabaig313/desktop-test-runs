//! The app as an Android library, which `MainActivity` loads.
//!
//! `app!` names the root view. It also zeroes memory that the app frees, so no secret stays there.

framebind_android::app!(|| framebind_android::AppConfig::new({{crate_snake}}::app));
