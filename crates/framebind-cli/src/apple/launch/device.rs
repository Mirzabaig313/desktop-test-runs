//! `run ios`: installs the signed app on an iPhone with `devicectl` and starts it.
//!
//! The developer names the device, since the text output of `devicectl list devices` is not stable.
//! The console shows the app's standard output and error, but not the shell's `os_log` lines, which
//! `devicectl` does not carry. Checked against the help of Xcode 27 beta, not on a device.

use super::Run;
use crate::exit::Failure;
use crate::system::Invocation;

/// The longest name or identifier passed to `devicectl`.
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

/// A name that starts with `-` would be an option.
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
