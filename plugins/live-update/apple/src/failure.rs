//! The failure of a call, as the engine and the app read it.

use framebind_core::plugin::{HALF_FAILED_CODE, PluginError};

/// The failure of a call. `message` is fixed text.
pub(crate) fn failed(message: &'static str) -> PluginError {
    PluginError::Plugin {
        code: HALF_FAILED_CODE,
        message: message.to_owned(),
    }
}
