use framebind_core::{BuildCx, ElementId, LayoutStyle, View, memo, untrack};

/// Shows the view that `make` gives for `key`, and makes a new one when `key` changes. It fills its
/// parent.
pub(crate) fn switched<K: Clone + PartialEq + 'static>(
    key: impl Fn() -> K + 'static,
    make: impl Fn(K) -> Box<dyn View> + 'static,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let key = memo(key);
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            grow: 1.0,
            ..LayoutStyle::default()
        });
        cx.bind_children(e, move |cx| {
            let key = key.get();
            // Only the key makes a new view, not what the view reads while it is built.
            untrack(|| vec![make(key).build(cx)])
        });
        e
    }
}
