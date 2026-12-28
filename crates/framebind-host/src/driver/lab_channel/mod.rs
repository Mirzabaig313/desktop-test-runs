//! Reads the lab channel on desktops: the environment variable [`LAB_VARIABLE`], with the rules of
//! the lab property. It is read once at the start, and only for an app that allows the lab
//! override.

use crate::AppConfig;
use crate::driver::BackendChoice;
use crate::lab_property::{DisplayChoice, merge};

#[cfg(test)]
mod tests;

/// The environment variable of the lab channel.
pub const LAB_VARIABLE: &str = "FRAMEBIND_RENDERER";

/// The lab keys that only a desktop shell reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LabChoices {
    /// The display that a Linux shell runs on (`display`).
    pub display: Option<DisplayChoice>,
    /// The backend that a Windows shell draws with (`backend`).
    pub backend: Option<BackendChoice>,
}

/// Applies the lab value from `read` to `config`, and returns the desktop keys. Without the lab
/// override `read` is not called. Ignored pairs are logged to `info` as a count.
pub fn lab_config(
    config: AppConfig,
    read: impl FnOnce() -> Option<Vec<u8>>,
    info: &dyn Fn(&str),
) -> (AppConfig, LabChoices) {
    if !config.renderer().allows_lab_override() {
        return (config, LabChoices::default());
    }
    let value = read().unwrap_or_default();
    // `apply_lab_property` drops the desktop keys.
    let merged = merge(config.renderer(), &value);
    let choices = LabChoices {
        display: merged.display,
        backend: merged.backend,
    };
    (config.apply_lab_property(&value, info), choices)
}
