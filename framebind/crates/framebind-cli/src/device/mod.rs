//! The devices `adb devices` lists, the rule that picks the one ready device, and a device's
//! properties through `adb -s <serial> shell getprop`. `doctor`'s device row and `build --abi
//! device` read devices through this module. A serial is used to ask its device and is never
//! printed (`-v` shows each command line); of a property, only a value from a fixed set
//! ([`ABIS`]) or a number reaches a sentence.

#[cfg(test)]
mod tests;

use std::path::Path;

use crate::system::{Invocation, System, announce};

/// The ABIs a build makes (`-Pframebind.abis`), so the ones a device must have.
pub(crate) const ABIS: [&str; 2] = ["arm64-v8a", "x86_64"];

/// The property that names a device's ABI.
pub(crate) const ABI_PROPERTY: &str = "ro.product.cpu.abi";

/// A device's state as `adb devices` prints it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    /// `device`: ready for commands.
    Ready,
    /// `unauthorized`: USB debugging is not allowed for this computer yet.
    Unauthorized,
    /// Any other state (`offline`, `no permissions`).
    Other,
}

/// One device line of `adb devices`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) serial: String,
    pub(crate) state: State,
}

/// Why no single device is the one to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotOne {
    /// No device is ready, and none is unauthorized.
    None,
    /// No device is ready, and one or more ask for USB debugging to be allowed.
    Unauthorized,
    /// More than one device is ready.
    Several,
}

/// The device lines of `adb devices`' output: each `<serial>\t<state>` line; the header, the
/// daemon's start lines and blank lines hold no tab and are skipped. `lines` come without their
/// `\r` ([`crate::system::Captured::output_lines`]).
pub(crate) fn parse(lines: &[String]) -> Vec<Listed> {
    lines
        .iter()
        .filter_map(|line| line.split_once('\t'))
        .map(|(serial, state)| Listed {
            serial: serial.to_owned(),
            state: match state.trim() {
                "device" => State::Ready,
                "unauthorized" => State::Unauthorized,
                _ => State::Other,
            },
        })
        .collect()
}

/// Runs `adb devices` in `folder` and parses what it lists; none when adb cannot start or
/// exits with an error. `adb devices` starts an adb server when none runs, and that server
/// keeps running after the tool exits.
pub(crate) fn list(
    system: &dyn System,
    verbose: bool,
    adb: &Path,
    folder: &Path,
) -> Option<Vec<Listed>> {
    let invocation = Invocation::new(adb, folder).arg("devices");
    announce(&invocation, verbose);
    let captured = system.run(&invocation).ok()?;
    captured
        .status
        .succeeded()
        .then(|| parse(&captured.output_lines()))
}

/// The one ready device of `listed`. A device in another state is skipped, so an offline
/// device beside a ready one is no error.
pub(crate) fn the_one(listed: &[Listed]) -> Result<&Listed, NotOne> {
    let mut ready = listed.iter().filter(|device| device.state == State::Ready);
    match (ready.next(), ready.next()) {
        (Some(one), None) => Ok(one),
        (Some(_), Some(_)) => Err(NotOne::Several),
        (None, _)
            if listed
                .iter()
                .any(|device| device.state == State::Unauthorized) =>
        {
            Err(NotOne::Unauthorized)
        }
        (None, _) => Err(NotOne::None),
    }
}

/// Property `name` of device `serial`, from `adb -s <serial> shell getprop <name>` in
/// `folder`: the first line that is not blank, trimmed; none when adb cannot start, exits with
/// an error, or prints only blank lines.
pub(crate) fn property(
    system: &dyn System,
    verbose: bool,
    adb: &Path,
    folder: &Path,
    serial: &str,
    name: &str,
) -> Option<String> {
    let invocation = Invocation::new(adb, folder).args(["-s", serial, "shell", "getprop", name]);
    announce(&invocation, verbose);
    let captured = system
        .run(&invocation)
        .ok()
        .filter(|captured| captured.status.succeeded())?;
    captured
        .output_lines()
        .iter()
        .map(|line| line.trim())
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

/// `text` as one of [`ABIS`], exactly; none for any other ABI.
pub(crate) fn abi_of(text: &str) -> Option<&'static str> {
    ABIS.into_iter().find(|known| *known == text)
}
