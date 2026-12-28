//! The registry texts that hold Windows' values, and how a stored text is read.

use crate::source::System;

/// A registry text under `HKEY_LOCAL_MACHINE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RegistryText {
    pub(crate) key: &'static str,
    pub(crate) name: &'static str,
}

pub(crate) const MODEL: RegistryText = RegistryText {
    key: r"HARDWARE\DESCRIPTION\System\BIOS",
    name: "SystemProductName",
};

/// The version as Windows' settings show it (`24H2`). Windows 10 before version 20H2 has none.
pub(crate) const OS_VERSION: RegistryText = RegistryText {
    key: r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
    name: "DisplayVersion",
};

pub(crate) trait Registry: Send + Sync {
    /// The UTF-16 units stored as `text`. `None` when there is no such value, or it is not text.
    fn read(&self, text: RegistryText) -> Option<Vec<u16>>;
}

pub(crate) struct WindowsSystem<R>(pub(crate) R);

impl<R: Registry> System for WindowsSystem<R> {
    fn model(&self) -> Option<String> {
        self.0.read(MODEL).map(|units| text_of(&units))
    }

    fn os_version(&self) -> Option<String> {
        self.0.read(OS_VERSION).map(|units| text_of(&units))
    }
}

/// The text before the first NUL, trimmed, as firmware pads its names. What is not UTF-16 becomes
/// U+FFFD.
fn text_of(units: &[u16]) -> String {
    let end = units.iter().position(|unit| *unit == 0);
    let text = String::from_utf16_lossy(&units[..end.unwrap_or(units.len())]);
    text.trim().to_owned()
}
