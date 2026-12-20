//! The lab channel of the desktops (desktop spec §4.4): the environment variable
//! [`LAB_VARIABLE`], read once at the start, before the driver is made, and only for an app that
//! allows the lab override. Its value follows the lab property's rules: at most 91 bytes of
//! printable ASCII, known keys only, and a refused pair is counted on the
//! `warning=RendererProp count=<n>` line, never quoted. Each shell reads the variable its own way
//! and gets the keys only a desktop has ([`LabChoices`]).

use crate::AppConfig;
use crate::lab_property::{BackendChoice, DisplayChoice, merge};

#[cfg(test)]
mod tests;

/// The environment variable that carries the lab channel on the desktops.
pub const LAB_VARIABLE: &str = "FRAMEBIND_RENDERER";

/// What the lab channel names that only a desktop shell reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LabChoices {
    /// The display a Linux shell runs on (`display`).
    pub display: Option<DisplayChoice>,
    /// The one backend a Windows shell draws with (`backend`).
    pub backend: Option<BackendChoice>,
}

/// `config` with the lab value `read` gives applied, and the desktop keys it names. `read` runs
/// only for an app that allows the lab override; an unset variable is an empty value. Ignored
/// pairs go to `info` as one count (`AppConfig::apply_lab_property`).
pub fn lab_config(
    config: AppConfig,
    read: impl FnOnce() -> Option<Vec<u8>>,
    info: &dyn Fn(&str),
) -> (AppConfig, LabChoices) {
    if !config.renderer().allows_lab_override() {
        return (config, LabChoices::default());
    }
    let value = read().unwrap_or_default();
    // `apply_lab_property` drops the desktop keys, so they are read from the merge.
    let merged = merge(config.renderer(), &value);
    let choices = LabChoices {
        display: merged.display,
        backend: merged.backend,
    };
    (config.apply_lab_property(&value, info), choices)
}
