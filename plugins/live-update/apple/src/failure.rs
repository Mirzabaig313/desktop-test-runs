use framebind_core::plugin::{HALF_FAILED_CODE, PluginError};

/// `message` is fixed text, never the system's.
pub(crate) fn failed(message: &'static str) -> PluginError {
    PluginError::Plugin {
        code: HALF_FAILED_CODE,
        message: message.to_owned(),
    }
}
