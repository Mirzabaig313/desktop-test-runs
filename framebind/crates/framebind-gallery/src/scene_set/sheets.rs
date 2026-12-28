//! S3, a page of cards under an opaque sheet and a dialog, and S9, the same with the island dialog.

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutStyle, Offsets, Position, Signal, View, Visual,
};
use framebind_widgets::{
    ColorRole, DialogMotion, SPACE, TypeRole, button, column, default_theme, dialog, text,
};

use super::{Controls, feed, root};

/// The share of the page's height that the sheet covers.
const SHEET_PERCENT: f32 = 60.0;

/// The dialog is in the root box, so its scrim covers the whole window.
pub(super) fn page(c: Controls) -> impl View {
    let motion = if c.island {
        DialogMotion::Island
    } else {
        DialogMotion::Platform
    };
    page_over(
        c,
        dialog(
            c.dialog,
            "Fixture dialog",
            text("A dialog over the sheet and the cards.").style(TypeRole::Body),
        )
        .button("Close", || {})
        .motion(motion)
        // A frame at rest shows the settled dialog. The interactive page and S9 show the motion.
        .animated(c.interactive || (c.island && !c.settled)),
    )
}

/// The cards and the sheet, with `over` last in the root box.
pub(super) fn page_over(c: Controls, over: impl View + 'static) -> impl View {
    root((
        feed::page(c.offset, false),
        sheet(c.sheet, c.interactive.then_some(c.dialog)),
        over,
    ))
}

/// An opaque box over the lower part of the window, empty until `shown`. It is absolute, so the
/// safe area does not move it. "Done" sets `opens`.
fn sheet(shown: Signal<bool>, opens: Option<Signal<bool>>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let dark = cx.env().dark;
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                bottom: Some(0.0),
                start: Some(0.0),
                end: Some(0.0),
                ..Offsets::default()
            },
            height: Dimension::Percent(SHEET_PERCENT),
            ..LayoutStyle::default()
        });
        cx.bind_visual(e, move || {
            Visual::default().background(
                shown
                    .get()
                    .then(|| default_theme(dark.get()).colors.get(ColorRole::Surface)),
            )
        });
        cx.bind_children(e, move |cx| {
            if shown.get() {
                vec![sheet_content(opens).build(cx)]
            } else {
                Vec::new()
            }
        });
        e
    }
}

fn sheet_content(opens: Option<Signal<bool>>) -> impl View {
    let done = match opens {
        Some(dialog) => button("Done").on_tap(move || dialog.set(true)),
        None => button("Done"),
    };
    column((
        text("Sheet").style(TypeRole::Headline),
        text("An opaque sheet over the lower part of the page.").style(TypeRole::Body),
        done,
    ))
    .gap(SPACE.s)
    .padding(SPACE.l)
}
