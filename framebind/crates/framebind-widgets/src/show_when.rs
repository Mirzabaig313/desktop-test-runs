//! A child that exists only while a condition holds.

use framebind_core::{BuildCx, Dimension, ElementId, LayoutStyle, Position, View, memo, untrack};

/// A view that builds `make`'s child while `cond` is true, and holds nothing while it is false.
///
/// `cond` runs in a memo: it follows every signal it reads, but `make` runs again, and the child
/// is built or disposed, only when its answer changes. A signal that `make` reads while it
/// builds does not rebuild the child: read signals in the child's own bindings. Hiding disposes
/// the child's scope, with its bindings, handlers and tickers, so showing it again starts from
/// a fresh child.
///
/// While the answer is false the view is an absolutely placed box of no size, which a parent's
/// flow skips: a column's [`gap`](crate::Flex::gap) does not count the empty slot. While it is
/// true the view is a plain column around the child, so a [`grow`](crate::Flex::grow) the child
/// asks for stops at that column and fills nothing beyond the child's own content.
///
/// It has no accessibility node: the child's nodes stand alone. The wrapper is built once, so
/// nothing is allocated while the answer stays the same.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::{column, show_when, switch, text};
///
/// fn app() -> impl View {
///     let more = signal(false);
///     column((
///         switch("Show more").toggled(move || more.get()).on_change(move |on| more.set(on)),
///         show_when(move || more.get(), || text("Built when the switch goes on")),
///     ))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn show_when<V: View + 'static>(
    cond: impl Fn() -> bool + 'static,
    make: impl Fn() -> V + 'static,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let shown = memo(cond);
        let slot = cx.element();
        cx.bind_layout(slot, move || {
            if shown.get() {
                LayoutStyle::default()
            } else {
                LayoutStyle {
                    position: Position::Absolute,
                    width: Dimension::Dp(0.0),
                    height: Dimension::Dp(0.0),
                    ..LayoutStyle::default()
                }
            }
        });
        cx.bind_children(slot, move |cx| {
            if !shown.get() {
                return Vec::new();
            }
            vec![untrack(|| make().build(cx))]
        });
        slot
    }
}
