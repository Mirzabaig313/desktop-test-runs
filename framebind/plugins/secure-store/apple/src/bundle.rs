//! Which app this is: the service name that its items carry, and whether it is an app at all.

use std::path::Path;

use crate::items::Service;

/// What the program's main bundle says of itself, as plain values.
pub(crate) struct BundleFacts {
    /// `None` for a program with no `Info.plist`.
    pub(crate) identifier: Option<String>,
    pub(crate) path: String,
    /// Its `Info.plist` has `NSExtension`.
    pub(crate) declares_an_extension: bool,
}

impl BundleFacts {
    /// The service of the app's items. `None` when there is no store for this program: it has no
    /// id, or it is an app extension, which has a folder of its own and so would take the app for a
    /// new install and erase its secrets.
    pub(crate) fn service(&self) -> Option<Service> {
        let has_extension_path = Path::new(&self.path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("appex"));
        if has_extension_path || self.declares_an_extension {
            return None;
        }
        Service::of_app(self.identifier.as_deref()?)
    }
}

/// Whether this iPhone program runs on a Mac.
#[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
pub(crate) fn is_on_a_mac() -> bool {
    use objc2::rc::autoreleasepool;
    use objc2_foundation::NSProcessInfo;

    autoreleasepool(|_| {
        let process = NSProcessInfo::processInfo();
        process.isiOSAppOnMac() || process.isMacCatalystApp()
    })
}

/// The main bundle's.
#[cfg(target_vendor = "apple")]
pub(crate) fn main_bundle() -> BundleFacts {
    use objc2::rc::autoreleasepool;
    use objc2_foundation::{NSBundle, ns_string};

    autoreleasepool(|_| {
        let bundle = NSBundle::mainBundle();
        BundleFacts {
            identifier: bundle.bundleIdentifier().map(|id| id.to_string()),
            path: bundle.bundlePath().to_string(),
            declares_an_extension: bundle
                .objectForInfoDictionaryKey(ns_string!("NSExtension"))
                .is_some(),
        }
    })
}
