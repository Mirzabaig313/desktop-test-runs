use framebind_core::{BuildCx, ElementId, LayoutStyle, View, WidthClass, memo, untrack};

/// Called once per build.
type Make = Box<dyn Fn(WidthClass, &mut BuildCx) -> ElementId>;

/// A child built for the window's width class: see [`width_layout`].
#[must_use]
pub struct WidthLayout {
    make: Make,
    grow: f32,
}

/// A view that builds `make`'s child for the window's [width
/// class](framebind_core::WindowSize::width_class), and builds it again when the class changes. A
/// resize within a class rebuilds nothing.
///
/// A rebuild drops the old child with its state and the keyboard focus. Keep state that must
/// survive in signals made outside `make`. Signals that `make` reads do not rebuild the child: read
/// them in the child's own bindings.
///
/// The first build comes before the window has a size and gets [`WidthClass::Compact`], so an app
/// that starts in a wide window builds its child twice.
///
/// ```
/// use framebind_core::{BuildCx, ElementId, View, WidthClass, signal};
/// use framebind_widgets::{button, column, row, text, width_layout};
///
/// fn tally() -> impl View {
///     move |cx: &mut BuildCx| -> ElementId {
///         // Outside `make`, so a new class does not reset it.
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
/// The child sits in a plain column. For a child that should [`grow`](crate::Flex::grow) with the
/// parent, also set [`WidthLayout::grow`].
pub fn width_layout<V: View + 'static>(make: impl Fn(WidthClass) -> V + 'static) -> WidthLayout {
    WidthLayout {
        make: Box::new(move |class, cx| make(class).build(cx)),
        grow: 0.0,
    }
}

impl WidthLayout {
    /// The share of the parent's free space that the column around the child takes, as
    /// [`Flex::grow`](crate::Flex::grow).
    pub fn grow(mut self, g: f32) -> Self {
        self.grow = g;
        self
    }
}

impl View for WidthLayout {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let WidthLayout { make, grow } = self;
        let size = cx.env().window_size;
        // A memo and not an effect with a signal. This binding then runs before the old child's own
        // readers of the window size, and drops them before they see a width outside their class.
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
