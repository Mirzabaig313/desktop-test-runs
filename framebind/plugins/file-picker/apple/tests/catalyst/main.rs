//! A small Catalyst app for a person, whose buttons pick, cancel and pick again over UIKit's
//! document picker. It prints what the half answered: a code, or a file's type and size, never its
//! name. `run.sh` builds the bundle and starts it.
//!
//! With no bundle, as `cargo test` starts it, it does nothing.

#[cfg(all(target_os = "ios", target_abi = "macabi"))]
mod app;
#[cfg(all(target_os = "ios", target_abi = "macabi"))]
mod picks;
#[cfg(all(target_os = "ios", target_abi = "macabi"))]
#[path = "../rect/mod.rs"]
mod rect;

#[cfg(all(target_os = "ios", target_abi = "macabi"))]
fn main() {
    if app::has_bundle() {
        app::run();
    } else {
        println!("skipped: started by tests/catalyst/run.sh");
    }
}

#[cfg(not(all(target_os = "ios", target_abi = "macabi")))]
fn main() {
    println!("skipped: a Catalyst app, started by tests/catalyst/run.sh");
}
