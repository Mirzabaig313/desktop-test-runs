//! The devices `adb devices` lists, the rule that picks the device to use, and a device's
//! properties through `adb -s <serial> shell getprop`. `doctor`'s device row, `build --abi
//! device` and `run` read devices through this module. A serial is used to ask its device and
//! is never printed (`-v` shows each command line), and only a serial of [`is_serial`]'s
//! characters is ever passed on to `adb`; of a property, only a value from a fixed set
//! ([`ABIS`]) or a number reaches a sentence.

#[cfg(test)]
mod tests;

use std::path::Path;

use crate::system::{Invocation, Os, System, announce};

/// The ABIs a build makes (`-Pframebind.abis`), so the ones a device must have.
pub(crate) const ABIS: [&str; 2] = ["arm64-v8a", "x86_64"];

/// The property that names a device's ABI.
pub(crate) const ABI_PROPERTY: &str = "ro.product.cpu.abi";

/// The most characters of a serial the tool passes to `adb -s`; USB serials are 8 to 20 and an
/// mDNS name is under 60.
pub(crate) const MAX_SERIAL_CHARS: usize = 64;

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

/// Why the device to use is not clear (`run`'s choice, [`pick`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// No device is ready, and none is unauthorized.
    NoneReady,
    /// No ready device, or the named one, waits for USB debugging to be allowed.
    Unauthorized,
    /// More than one device is ready and none was named.
    Several,
    /// The named serial is not in the list.
    NotAttached,
    /// The named device is listed in a state other than `device` and `unauthorized`.
    NotReady,
    /// The device to use has a serial [`is_serial`] refuses, so the tool cannot pass it on.
    OddSerial,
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
/// keeps running after the tool exits. On Windows the server is started by a step of its own,
/// [`System::start_server`], so that it does not hold the tool's output open.
pub(crate) fn list(
    system: &dyn System,
    verbose: bool,
    adb: &Path,
    folder: &Path,
) -> Option<Vec<Listed>> {
    if system.os() == Os::Windows {
        let server = Invocation::new(adb, folder).arg("start-server");
        announce(&server, verbose);
        if !system.start_server(&server).ok()?.succeeded() {
            return None;
        }
    }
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

/// The device to use: the one in `listed` with serial `named` when a serial is named (it must be
/// ready, and its serial must be exactly equal), else [`the_one`]. A serial that is not
/// [`is_serial`] is refused whoever chose it, since it would become an argument of `adb`.
pub(crate) fn pick<'a>(listed: &'a [Listed], named: Option<&str>) -> Result<&'a Listed, Refusal> {
    let chosen = match named {
        Some(serial) => {
            let found = listed
                .iter()
                .find(|device| device.serial == serial)
                .ok_or(Refusal::NotAttached)?;
            match found.state {
                State::Ready => found,
                State::Unauthorized => return Err(Refusal::Unauthorized),
                State::Other => return Err(Refusal::NotReady),
            }
        }
        None => the_one(listed).map_err(|not_one| match not_one {
            NotOne::None => Refusal::NoneReady,
            NotOne::Unauthorized => Refusal::Unauthorized,
            NotOne::Several => Refusal::Several,
        })?,
    };
    if is_serial(&chosen.serial) {
        Ok(chosen)
    } else {
        Err(Refusal::OddSerial)
    }
}

/// Whether `text` is a serial the tool passes to `adb -s`: 1 to [`MAX_SERIAL_CHARS`] ASCII
/// letters, digits, `.`, `_`, `:` and `-`, not starting with `-`. That covers USB serials,
/// `emulator-5554`, `<host>:<port>` and mDNS names, and holds nothing that is an option or that
/// a shell reads. An IPv6 serial
/// (`[fe80::1]:5555`) is refused, as is any other form.
pub(crate) fn is_serial(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_SERIAL_CHARS
        && !text.starts_with('-')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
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
