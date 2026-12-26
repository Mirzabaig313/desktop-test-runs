//! The app as an Apple static library: `framebind-apple` hosts it, and this library, which links
//! the host and so carries its C functions, is what the Swift shell in `apple/` links.
//!
//! `app!` names the root view and installs the `ZeroOnFree` allocator, so memory the app frees
//! is zeroed first and no secret stays in freed memory.

framebind_apple::app!(|| framebind_apple::AppConfig::new({{crate_snake}}::app));
