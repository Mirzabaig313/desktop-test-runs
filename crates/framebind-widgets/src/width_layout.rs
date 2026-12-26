//! A child built for the window's width class.

use framebind_core::{BuildCx, ElementId, LayoutStyle, View, WidthClass, memo, untrack};

/// The child `make` builds for one width class: called once per build, with the class.
type Make = Box<dyn Fn(WidthClass, &mut BuildCx) -> ElementId>;

/// A view whose child is built for the window's width class: see [`width_layout`].
#[must_use]
pub struct WidthLayout {
    make: Make,
    grow: f32,
}

/// A view that builds `make`'s child for the window's
/// [width class](framebind_core::WindowSize::width_class), and builds it again only when the
/// class changes.
///
/// The class is a memo of [`Env::window_size`](framebind_core::Env::window_size), read by the
/// binding that builds the child, so a resize within one class rebuilds nothing; it costs the
/// heap operations of the builder's box and of that memo, no more. A class change disposes the
/// old child before any reader of the window size inside it runs again, so no part of a child
/// sees a width outside its class. `make` runs untracked: a signal it reads while it builds does
/// not rebuild the child, so read signals in the child's own bindings. Dark mode, the font scale
/// and bold text reach the child through those bindings, with no rebuild.
///
/// A rebuild disposes the old child's scope, with the signals, bindings, handlers and timers
/// made in it: keep state that must outlive a class change in signals made outside `make`, and
/// read them in the child's bindings. A focused element the rebuild removes loses the keyboard
/// focus, as any removed element does: the focus is on nothing until it is moved again, and a
/// screen reader's focus goes to the window. The first build sees the window before the host
/// has sized it, 0 by 0, which is [`WidthClass::Compact`], so an app that starts in a wider
/// window builds its child twice.
///
/// A count made outside `make` keeps its value when the class changes:
///
/// ```
/// use framebind_core::{BuildCx, ElementId, View, WidthClass, signal};
/// use framebind_widgets::{button, column, row, text, width_layout};
///
/// fn tally() -> impl View {
///     move |cx: &mut BuildCx| -> ElementId {
///         // Outside `make`: the class change below does not reset it.
///         let taps = signal(0_u32);
///         width_layout(move |class| {
///             let shown = text(move || format!("Taps: {}", taps.get()));
///             let add = button("Add").on_tap(move || taps.set(taps.get_untracked() + 1));
///             if class >= WidthClass::Medium {
///                 row((shown, add))
///             } else {
///                 column((shown, add))
///             }
///         })
///         .build(cx)
///     }
/// }
/// # use framebind_test::{Finder, TestApp, TestAppConfig};
/// # let config = TestAppConfig {
/// #     width_px: 320,
/// #     height_px: 800,
/// #     scale: 1.0,
/// #     ..TestAppConfig::default()
/// # };
/// # let mut app = TestApp::from_config(config, tally);
/// # app.tap(&Finder::label("Add"));
/// # app.settle();
/// # app.app_mut().set_viewport(700, 800, 1.0);
/// # app.settle();
/// # let tree = app.tree();
/// # let shown = tree.nodes.iter().any(|(_, n)| n.value() == Some("Taps: 1"));
/// # assert!(shown, "the count survives the class change");
/// ```
///
/// The view is a plain column around the child: a generic container in the accessibility tree,
/// as every plain box is, with no role or label of its own. A [`grow`](crate::Flex::grow) the
/// child asks for stops at that column unless [`WidthLayout::grow`] gives the column a share
/// too.
pub fn width_layout<V: View + 'static>(make: impl Fn(WidthClass) -> V + 'static) -> WidthLayout {
    WidthLayout {
        make: Box::new(move |class, cx| make(class).build(cx)),
        grow: 0.0,
    }
}

impl WidthLayout {
    /// Share of the parent's free space the column around the child takes on the parent's main
    /// axis, as [`Flex::grow`](crate::Flex::grow): with a child that grows too, the child fills
    /// what its parent leaves, as at a screen's root.
    pub fn grow(mut self, g: f32) -> Self {
        self.grow = g;
        self
    }
}

impl View for WidthLayout {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let WidthLayout { make, grow } = self;
        let size = cx.env().window_size;
        // A memo, not an effect that writes a signal: a write of the window size queues the
        // children binding through the memo in the same flush round as the old child's own
        // readers of the size, and it runs first (it was made first), so it disposes the old
        // child before any of them sees a width outside its class.
        let class = memo(move || size.get().width_class());
        let slot = cx.element();
        if grow != 0.0 {
            cx.bind_layout(slot, move || LayoutStyle {
                grow,
                ..LayoutStyle::default()
            });
        }
        cx.bind_children(slot, move |cx| {
            let class = class.get();
            vec![untrack(|| make(class, cx))]
        });
        slot
    }
}
