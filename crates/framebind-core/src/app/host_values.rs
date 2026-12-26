//! The app built with the host's values ([`App::with_host_values`]).

use framebind_text::TextPainter;

use super::App;
use crate::host_values::HostValues;
use crate::view::View;

impl App {
    /// [`App::new`], with `values` kept in the app before `root` runs, so
    /// [`app_folders`](crate::app_folders), [`device_info`](crate::device_info) and
    /// [`app_version`](crate::app_version) answer from them in the root's build and for the
    /// app's whole life. [`App::new`] is this call with [`HostValues::new`], whose readers all
    /// answer `None`.
    ///
    /// A host calls it through its app config (`framebind-host`'s
    /// `AppConfig::with_host_values`); an app has no reason to call it.
    pub fn with_host_values<V: View>(
        text: TextPainter,
        values: HostValues,
        root: impl FnOnce() -> V,
    ) -> App {
        App::build_with_values(text, values, root)
    }
}
