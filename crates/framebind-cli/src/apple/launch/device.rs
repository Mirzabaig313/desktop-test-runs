//! `run ios`: install the signed bundle on one iPhone with `xcrun devicectl` and launch it with
//! the console attached, until the app ends or Ctrl-C.
//!
//! The calls are `devicectl device install app --device <id> <bundle>` and `devicectl device
//! process launch --device <id> --terminate-existing --console <bundle id>`, read from
//! `xcrun devicectl <subcommand> --help` (Xcode 27 beta); they are not run against a device in
//! any test. A device refuses an ad-hoc app, so a run without `--sign` and `--profile` is refused
//! before anything runs. The device is named with `--device` (a name, an identifier, a serial
//! number or a UDID, which `xcrun devicectl list devices` shows): the human output of
//! `list devices` is not stable and its JSON is not read, so the tool picks no device itself.
//! `--console` carries the app's standard output and error; the shell's `os_log` lines do not
//! reach the Mac from a device through `devicectl`, so there are none to follow. The name is
//! one argument, and one that starts with `-` or holds a control character is refused, so it
//! can be neither an option of `devicectl` nor a second command line.

use super::Run;
use crate::exit::Failure;
use crate::system::Invocation;

/// The most characters of a device name or identifier the tool passes to `devicectl`.
const MAX_DEVICE_CHARS: usize = 128;

pub(super) fn run(run: &Run<'_>) -> Result<(), Failure> {
    if run.options.sign.is_none() {
        return Err(Failure::setup(
            "an iPhone runs only a signed app, and an ad-hoc build is refused: give --sign \
             <identity> and --profile <file> (a development identity and a provisioning profile \
             that lists this iPhone)",
        ));
    }
    let Some(device) = run.options.device.as_deref() else {
        return Err(Failure::setup(
            "run ios needs --device <name or identifier of the iPhone>; xcrun devicectl list \
             devices shows them",
        ));
    };
    check_device(device)?;
    let xcrun = run.tool("xcrun")?;
    let built = run.build()?;
    let folder = built.app.folder.as_path();
    let devicectl = |words: &[&str]| {
        Invocation::new(&xcrun, folder)
            .without_input()
            .arg("devicectl")
            .args(["device"])
            .args(words)
            .args(["--device", device])
    };
    let install = devicectl(&["install", "app"]).arg(&built.made.bundle);
    if !run.stream(&install, "xcrun")?.succeeded() {
        return Err(Failure::step_failed(
            "devicectl install failed; its message is above (the iPhone must be unlocked, trust \
             this Mac, have Developer Mode on and be in the provisioning profile)",
        ));
    }
    run.say("ok install")?;
    let launch = devicectl(&["process", "launch"])
        .args(["--terminate-existing", "--console"])
        .arg(&built.app.settings.id);
    run.say(
        "Starting the app on the iPhone; its standard output and error follow; Ctrl-C ends it.",
    )?;
    if run.supervise(&launch, "xcrun")?.succeeded() {
        return Ok(());
    }
    Err(Failure::step_failed(
        "devicectl launch ended with an error; its message is above",
    ))
}

/// The device as one argument of `devicectl`: 1 to [`MAX_DEVICE_CHARS`] characters, no control
/// character, and not starting with `-`.
fn check_device(device: &str) -> Result<(), Failure> {
    let length = device.chars().count();
    if length == 0
        || length > MAX_DEVICE_CHARS
        || device.starts_with('-')
        || device.chars().any(char::is_control)
    {
        return Err(Failure::bad_arguments(
            "--device takes the name or the identifier of an iPhone",
        ));
    }
    Ok(())
}
