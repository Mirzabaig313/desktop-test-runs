//! Windows' values: which texts of the registry hold them, and what a stored text gives.

use crate::source::System;

/// A text of the registry: its key under `HKEY_LOCAL_MACHINE` and its name there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RegistryText {
    pub(crate) key: &'static str,
    pub(crate) name: &'static str,
}

/// The firmware's name of the computer.
pub(crate) const MODEL: RegistryText = RegistryText {
    key: r"HARDWARE\DESCRIPTION\System\BIOS",
    name: "SystemProductName",
};

/// Windows' version as its settings show it (`24H2`). A Windows 10 before version 20H2 has none.
pub(crate) const OS_VERSION: RegistryText = RegistryText {
    key: r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
    name: "DisplayVersion",
};

/// The registry, asked for one text.
pub(crate) trait Registry: Send + Sync {
    /// The UTF-16 units stored as `text`; `None` when there is no such value, or none of text.
    fn read(&self, text: RegistryText) -> Option<Vec<u16>>;
}

/// Windows over its registry.
pub(crate) struct WindowsSystem<R>(pub(crate) R);

impl<R: Registry> System for WindowsSystem<R> {
    fn model(&self) -> Option<String> {
        self.0.read(MODEL).map(|units| text_of(&units))
    }

    fn os_version(&self) -> Option<String> {
        self.0.read(OS_VERSION).map(|units| text_of(&units))
    }
}

/// The text before the first NUL, with U+FFFD for what is not UTF-16, without the spaces around it
/// that firmware leaves.
fn text_of(units: &[u16]) -> String {
    let end = units.iter().position(|unit| *unit == 0);
    let text = String::from_utf16_lossy(&units[..end.unwrap_or(units.len())]);
    text.trim().to_owned()
}
