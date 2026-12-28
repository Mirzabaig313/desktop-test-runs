use framebind_core::{BuildCx, Dimension, ElementId, LayoutStyle, Position, View, memo, untrack};

/// A view that builds `make`'s child while `cond` is true, and nothing while it is false.
///
/// `cond` follows the signals it reads. Hiding drops the child with its state, and showing it again
/// builds a new one. Signals that `make` reads do not rebuild the child: read them in the child's
/// own bindings.
///
/// A hidden child takes no room in its parent, and no [`gap`](crate::Flex::gap). A visible one sits
/// in a plain column, so its [`grow`](crate::Flex::grow) does not reach the parent.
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
