use std::ffi::CStr;

use framebind_core::plugin::{PermissionState, PluginError};
use framebind_plugin_demo::DeviceInfo;
use framebind_plugin_demo::platform::DemoSource;

/// The product's identifier (`sys/sysctl.h`).
pub(crate) const PRODUCT: &CStr = c"hw.product";
/// Names the model where the system has no [`PRODUCT`]. `hw.machine` is the model on an iPhone, but
/// the processor's architecture on a Mac.
pub(crate) const OLDER_MODEL: &CStr = if cfg!(all(target_os = "ios", not(target_abi = "macabi"))) {
    c"hw.machine"
} else {
    c"hw.model"
};

pub(crate) trait System: Send + Sync {
    fn kernel_text(&self, name: &CStr) -> Option<String>;

    /// Major, minor, patch.
    fn os_version(&self) -> [isize; 3];

    /// `None` for a program with no bundle.
    fn app_version(&self) -> Option<String>;

    /// Asks the user, if they were not asked before, whether the app may post notifications. Waits
    /// for the answer with no deadline.
    fn ask_for_notifications(&self);

    /// The current `UNAuthorizationStatus`, or `None` when the system does not tell.
    fn authorization_status(&self) -> Option<isize>;
}

pub(crate) struct SystemSource(Box<dyn System>);

impl SystemSource {
    pub(crate) fn new(system: Box<dyn System>) -> SystemSource {
        SystemSource(system)
    }

    fn model(&self) -> Option<String> {
        self.0
            .kernel_text(PRODUCT)
            .or_else(|| self.0.kernel_text(OLDER_MODEL))
    }
}

impl DemoSource for SystemSource {
    fn device_info(&self) -> Result<DeviceInfo, PluginError> {
        Ok(DeviceInfo {
            model: self.model().unwrap_or_default(),
            os_version: version_text(self.0.os_version()),
            app_version: self.0.app_version().unwrap_or_default(),
        })
    }

    fn notifications_access(&self, ask: bool) -> Result<PermissionState, PluginError> {
        if ask {
            self.0.ask_for_notifications();
        }
        self.0
            .authorization_status()
            .and_then(state_of)
            .ok_or(PluginError::Missing)
    }
}

/// `27.3`, or `27.3.1` with a patch, as the system's settings write it.
fn version_text([major, minor, patch]: [isize; 3]) -> String {
    if patch == 0 {
        format!("{major}.{minor}")
    } else {
        format!("{major}.{minor}.{patch}")
    }
}

/// Maps a `UNAuthorizationStatus`. `None` for a value this crate does not know.
pub(crate) fn state_of(status: isize) -> Option<PermissionState> {
    match status {
        // Not determined: asking may show the dialog.
        0 => Some(PermissionState::Denied),
        // Denied: only the settings change it.
        1 => Some(PermissionState::Blocked),
        // Authorized, provisional (quiet notifications) and ephemeral (an app clip).
        2..=4 => Some(PermissionState::Granted),
        _ => None,
    }
}
