//! The half over this Mac's real notification center, for the person at the keyboard. It posts
//! notifications, prints what to do and what to look for, asks what the person saw, and ends
//! itself:
//!
//! ```sh
//! plugins/notifications/apple/tests/notices/run.sh --calls   # its head lists the cases
//! ```
//!
//! Only a program with a bundle identifier has a notification center, so `run.sh` puts this one in
//! a bundle. Run by `cargo test` it has none and posts nothing. The bundle started with no case is
//! the one that a tap started: it notes the tap for the case `--tapped`.

#[cfg(target_os = "macos")]
#[path = "../../../../live-update/apple/tests/notices/app.rs"]
mod app;
#[cfg(target_os = "macos")]
mod person;
#[cfg(target_os = "macos")]
mod steps;
#[cfg(target_os = "macos")]
mod taps;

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
    // On the main thread and before the launch ends, as a host makes it, so the tap that started
    // the app is heard.
    let notes = steps::Notes::new();
    let is_in_front = case != "--behind";
    std::thread::spawn(move || steps::run(&case, notes));
    app::run(is_in_front);
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("skipped: the native Mac's notification center only");
}
