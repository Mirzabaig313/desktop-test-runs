//! A right click, for a context menu: [`BuildCx::on_secondary_click_at`].

use super::BuildCx;
use crate::element::ElementId;

impl BuildCx<'_> {
    /// Calls `f` for a secondary click on `e`, such as a mouse's right click. The press and the
    /// release must both be on `e` or inside it. `f` gets the point of the release in `e`'s local
    /// dp.
    ///
    /// The click goes to the nearest element under the press that has such a handler. `f` runs at
    /// the release, unless `e` is then hidden ([`Semantics::hidden`](crate::Semantics::hidden)
    /// counts), behind a [modal](crate::Semantics::modal) element,
    /// [disabled](crate::Semantics::disabled) or has an [enabled value](Self::bind_enabled) that
    /// reads false. A disabled `e` still takes the click from the elements around it.
    ///
    /// A secondary press never taps, long-presses, drags or calls [`on_down`](Self::on_down), and
    /// leaves the focus as it is. It is written to [`Env::press`](crate::Env::press), so an open
    /// menu elsewhere closes.
    ///
    /// A keyboard and an accessibility service have no secondary click. Give them the same menu
    /// with [`on_context_key`](Self::on_context_key) and
    /// [`accessibility_action`](Self::accessibility_action).
    ///
    /// A later call replaces the handler.
    ///
    /// ```
    /// use framebind_core::{BuildCx, ElementId, Signal};
    ///
    /// /// `row` opens the app's menu where it was right-clicked.
    /// fn with_menu(cx: &mut BuildCx, row: ElementId, menu_at: Signal<Option<(f32, f32)>>) {
    ///     cx.on_secondary_click_at(row, move |x, y| menu_at.set(Some((x, y))));
    ///     cx.on_context_key(row, move || menu_at.set(Some((0.0, 0.0))));
    /// }
    /// ```
    pub fn on_secondary_click_at(&mut self, e: ElementId, f: impl FnMut(f32, f32) + 'static) {
        self.set_point_handler(e, f, |el| &mut el.rare.on_secondary_click_at);
    }
}
