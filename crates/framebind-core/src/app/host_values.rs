use framebind_text::TextPainter;

use super::App;
use crate::host_values::HostValues;
use crate::view::View;

impl App {
    /// [`App::new`] with `values` that [`app_folders`](crate::app_folders),
    /// [`device_info`](crate::device_info) and [`app_version`](crate::app_version) answer from,
    /// also while the root builds. With [`HostValues::new`] they all answer `None`.
    ///
    /// A host calls it through its app config.
    pub fn with_host_values<V: View>(
        text: TextPainter,
        values: HostValues,
        root: impl FnOnce() -> V,
    ) -> App {
        App::build_with_values(text, values, root)
    }
}
