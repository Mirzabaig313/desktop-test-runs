//! An element a right click asks for its context menu: [`BuildCx::on_secondary_click_at`].

use super::BuildCx;
use crate::element::ElementId;

impl BuildCx<'_> {
    /// Calls `f` for a secondary click on `e` (a mouse's right click): a press and a release of
    /// [`PointerButton::Secondary`](crate::PointerButton::Secondary), both on `e` or inside it.
    /// `f` gets where the button was released, in `e`'s local dp, for a menu to open there.
    ///
    /// The click goes to the nearest element with such a handler under the press, so a row
    /// answers for its text and icons, and a child with a handler of its own answers in its
    /// place. Nothing runs when the release is on no such element or on another one. `f` runs
    /// at the release, and only when `e` then is shown, is not behind a shown
    /// [modal](crate::Semantics::modal) element, is not
    /// [disabled](crate::Semantics::disabled) and has no
    /// [enabled value](Self::bind_enabled) that reads false. A disabled `e` still takes the
    /// click: it does not go on to an element around it. An element that is hidden from
    /// accessibility services ([`Semantics::hidden`](crate::Semantics::hidden)) or faded out,
    /// or is inside one that is, counts as not shown: put the handler on the row and not on an
    /// ornament in it.
    ///
    /// A secondary press is no touch: it never taps, long-presses or drags, shows no press,
    /// calls no [`on_down`](Self::on_down), and leaves the focus and the focus ring as they are.
    /// It is written to [`Env::press`](crate::Env::press) as a touch's is, so a field elsewhere
    /// masks its shown password and an open menu elsewhere closes. A long press and a right
    /// click are two handlers: an element that answers both registers both.
    /// [`App::pointer`](crate::App::pointer) says what a second button does while one is down.
    ///
    /// A keyboard and an accessibility service have no secondary click: give them the same menu
    /// with [`on_context_key`](Self::on_context_key) and
    /// [`accessibility_action`](Self::accessibility_action).
    ///
    /// One handler per element: a later call replaces the earlier one, which is dropped. It
    /// runs as the other handlers do (a fresh scope below the current one for each call).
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
        self.set_point_handler(e, f, |el| &mut el.on_secondary_click_at);
    }
}
