//! The app as a static library, which the Swift code in `apple/` links.
//!
//! `app!` names the root view. It also zeroes memory that the app frees, so no secret stays there.

framebind_apple::app!(|| {
    framebind_apple::AppConfig::new(dashboard::app).with_window_size(1200, 800)
});
