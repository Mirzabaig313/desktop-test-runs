//! What `create` prints at its end: the commands to run next. The app on this machine comes first,
//! since it needs no other device.

use crate::project::platforms::Platforms;
use crate::system::Os;

/// Printed with `--offline`.
pub(super) const LOCK_LEFT: &str =
    "Cargo.lock is not made (--offline); the first build makes it.\n";

/// The error when cargo is not found.
pub(super) const NO_CARGO: &str = "cargo is not in PATH or ~/.cargo/bin, so Cargo.lock is not \
    made. The app's files are written, and the first build makes Cargo.lock once Rust is installed";

/// The error when cargo cannot make the lock.
pub(super) const LOCK_FAILED: &str = "cargo generate-lockfile failed in the new app; its error is \
    above. The app's files are written, and the first build makes Cargo.lock";

const FIRST: &str = "Next, go to the new app's folder and run:\n  framebind doctor\n";

const LINUX: &str = "  framebind run linux  (the app, on this machine)\n";
const WINDOWS: &str = "  framebind run windows  (the app, on this machine)\n";
const MAC: &str = "  framebind run mac  (the app, on this Mac)\n";
const SIMULATOR: &str = "  framebind run ios-sim  (the app, in an iOS Simulator that is booted)\n";
const ANDROID: &str = "  framebind run  (the app, on an Android phone or emulator)\n";
const TESTS: &str = "  cargo test  (the app's tests)\n";

/// The commands that work on `os` for an app for `platforms`.
pub(super) fn next_steps(os: Os, platforms: Platforms) -> String {
    let on_a_mac = os == Os::MacOs;
    let steps: String = [
        (os == Os::Linux && platforms.linux, LINUX),
        (os == Os::Windows && platforms.windows, WINDOWS),
        (on_a_mac && platforms.mac, MAC),
        (on_a_mac && platforms.ios, SIMULATOR),
        (platforms.android, ANDROID),
    ]
    .into_iter()
    .filter_map(|(fits, step)| fits.then_some(step))
    .collect();
    if !steps.is_empty() {
        return format!("{FIRST}{steps}");
    }
    format!(
        "{FIRST}{TESTS}This machine builds the app for none of its platforms: build it on {}.\n",
        places(platforms)
    )
}

/// The machines that can build the app.
fn places(platforms: Platforms) -> String {
    [
        (platforms.apple(), "a Mac"),
        (platforms.linux, "Linux"),
        (platforms.windows, "Windows"),
    ]
    .into_iter()
    .filter_map(|(is_set, place)| is_set.then_some(place))
    .collect::<Vec<_>>()
    .join(" or ")
}
