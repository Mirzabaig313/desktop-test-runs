//! Boxes of a set size, which `row` and `column` have no option for.

use framebind_core::{BuildCx, Dimension, ElementId, LayoutStyle, View};

/// `child` in a box `dp` high.
pub(crate) fn fixed_height(dp: f32, child: impl View) -> impl View {
    let style = LayoutStyle {
        height: Dimension::Dp(dp),
        shrink: 0.0,
        ..LayoutStyle::default()
    };
    sized(style, child)
}

/// `child` in a box `dp` wide.
pub(crate) fn fixed_width(dp: f32, child: impl View) -> impl View {
    let style = LayoutStyle {
        width: Dimension::Dp(dp),
        shrink: 0.0,
        ..LayoutStyle::default()
    };
    sized(style, child)
}

/// `child` in a box that takes `part` of the free room, however large the child is.
pub(crate) fn share(part: f32, child: impl View) -> impl View {
    let style = LayoutStyle {
        basis: Dimension::Dp(0.0),
        grow: part,
        min_width: Dimension::Dp(0.0),
        min_height: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    };
    sized(style, child)
}

/// `child` in a box of this style.
pub(crate) fn sized(style: LayoutStyle, child: impl View) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, move || style);
        let child = child.build(cx);
        cx.set_children(e, &[child]);
        e
    }
}
