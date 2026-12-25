//! The plugin's [`DemoSource`] over the system's two values and the app's own version.

use framebind_core::plugin::{PermissionState, PluginError};
use framebind_plugin_demo::DeviceInfo;
use framebind_plugin_demo::platform::DemoSource;

/// The system, asked on a call's own thread, anew by each call.
pub(crate) trait System: Send + Sync {
    /// The computer's model; `None` when the system has none.
    fn model(&self) -> Option<String>;

    /// The system's own version; `None` when it does not tell.
    fn os_version(&self) -> Option<String>;
}

/// The values of one device and one app.
pub(crate) struct SystemSource {
    system: Box<dyn System>,
    app_version: String,
}

impl SystemSource {
    pub(crate) fn new(system: Box<dyn System>, app_version: String) -> SystemSource {
        SystemSource {
            system,
            app_version,
        }
    }
}

impl DemoSource for SystemSource {
    fn device_info(&self) -> Result<DeviceInfo, PluginError> {
        Ok(DeviceInfo {
            model: self.system.model().unwrap_or_default(),
            os_version: self.system.os_version().unwrap_or_default(),
            app_version: self.app_version.clone(),
        })
    }

    /// Neither system has a permission for posting notifications, so there is none to ask for.
    fn notifications_access(&self, _ask: bool) -> Result<PermissionState, PluginError> {
        Ok(PermissionState::Granted)
    }
}
