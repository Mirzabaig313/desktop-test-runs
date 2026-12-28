use framebind_core::plugin::{PermissionState, PluginError};
use framebind_plugin_demo::DeviceInfo;
use framebind_plugin_demo::platform::DemoSource;

/// Asked anew by each call, on the call's own thread.
pub(crate) trait System: Send + Sync {
    fn model(&self) -> Option<String>;

    fn os_version(&self) -> Option<String>;
}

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

    /// Neither system has a permission for posting notifications.
    fn notifications_access(&self, _ask: bool) -> Result<PermissionState, PluginError> {
        Ok(PermissionState::Granted)
    }
}
