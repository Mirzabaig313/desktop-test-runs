//! The half over this Mac's real notification center, for the person at the keyboard. It posts
//! notifications, prints what to do and what to look for, what the half answered and how long each
//! end took, and ends itself:
//!
//! ```sh
//! plugins/live-update/apple/tests/notices/run.sh   # its head lists the cases
//! ```
//!
//! Only a program with a bundle identifier has a notification center, so `run.sh` puts this one in
//! a bundle. A plain `cargo test` runs it without one, and it posts nothing.

#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
mod steps;

#[cfg(target_os = "macos")]
fn main() {
    use objc2_foundation::NSBundle;

    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        println!("skipped: posts real notifications only from the bundle of `run.sh`");
        return;
    }
    let case = std::env::args().nth(1).unwrap_or_default();
    if case == "--delegate" {
        app::set_own_delegate();
    }
    let is_in_front = case != "--behind";
    let asks = std::env::args().nth(2).is_some_and(|word| word == "--ask");
    std::thread::spawn(move || steps::run(&case, asks));
    app::run(is_in_front);
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("skipped: the native Mac's notification center only");
}
