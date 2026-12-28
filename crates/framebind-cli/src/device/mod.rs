//! The devices of `adb devices`, the choice of one of them, and its properties.
//!
//! A serial is passed to `adb` only after [`is_serial`], and is printed only as part of a `-v`
//! command line.

#[cfg(test)]
mod tests;

use std::path::Path;

use crate::system::{Invocation, Os, System, announce};

/// The ABIs the Gradle build makes (`-Pframebind.abis`).
pub(crate) const ABIS: [&str; 2] = ["arm64-v8a", "x86_64"];

pub(crate) const ABI_PROPERTY: &str = "ro.product.cpu.abi";

/// USB serials have 8 to 20 characters, mDNS names under 60.
pub(crate) const MAX_SERIAL_CHARS: usize = 64;

/// The state `adb devices` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    /// `device`: ready for commands.
    Ready,
    /// `unauthorized`: USB debugging is not allowed for this computer.
    Unauthorized,
    /// Any other, such as `offline` or `no permissions`.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) serial: String,
    pub(crate) state: State,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotOne {
    /// None is ready, and none is unauthorized.
    None,
    /// None is ready, and at least one is unauthorized.
    Unauthorized,
    /// More than one is ready.
    Several,
}

/// Why [`pick`] found no device to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// None is ready, and none is unauthorized.
    NoneReady,
    /// The named one, or one of several that are not ready, is unauthorized.
    Unauthorized,
    /// More than one is ready, and none was named.
    Several,
    /// The named one is not listed.
    NotAttached,
    /// The named one is in another state.
    NotReady,
    /// The serial fails [`is_serial`].
    OddSerial,
}

/// Reads the `<serial>\t<state>` lines. The header and the daemon's own lines hold no tab.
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

/// Runs `adb devices`. `None` when that fails.
///
/// `adb` starts a server that outlives the tool. On Windows a step of its own starts it, so that it
/// does not hold the tool's output open ([`System::start_server`]).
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

/// The one ready device. Devices in another state are skipped.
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

/// The device with serial `named`, or [`the_one`] when none is named.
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

/// Whether `text` may become an argument of `adb -s`. Takes USB serials, `emulator-5554`,
/// `<host>:<port>` and mDNS names, but no IPv6 address, no option and nothing a shell reads.
pub(crate) fn is_serial(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_SERIAL_CHARS
        && !text.starts_with('-')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
}

/// The first line `getprop` prints for `name` that is not blank. `None` when `adb` fails.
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

pub(crate) fn abi_of(text: &str) -> Option<&'static str> {
    ABIS.into_iter().find(|known| *known == text)
}
