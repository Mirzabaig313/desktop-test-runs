//! S3, stacked sheets: a page of cards, an opaque sheet over its lower part, and a dialog with
//! its scrim over both. S9 is the same page with the dialog in the island motion.

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutStyle, Offsets, Position, Signal, View, Visual,
};
use framebind_widgets::{
    ColorRole, DialogMotion, SPACE, TypeRole, button, column, default_theme, dialog, text,
};

use super::{Controls, feed, root};

/// The share of the page's height the sheet covers, from the bottom.
const SHEET_PERCENT: f32 = 60.0;

/// The cards, the sheet (shown while `c.sheet` holds) and the dialog (open while `c.dialog`
/// holds), in the root box: the dialog's scrim covers the whole window from there. When
/// `c.interactive` holds, the sheet's "Done" button opens the dialog; the dialog's "Close"
/// button closes it either way. With `c.island` the dialog has the island motion.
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
        // A frame the lab measures of S3 shows the settled dialog; the interactive page is the
        // benchmark workload, which moves as a dialog does, and S9 shows the motion itself
        // unless the lab times its settled frame.
        .animated(c.interactive || (c.island && !c.settled)),
    )
}

/// The cards and the sheet as [`page`] builds them, with `over` last in the root box: a dialog
/// built there covers the whole window with its scrim.
pub(super) fn page_over(c: Controls, over: impl View + 'static) -> impl View {
    root((
        feed::page(c.offset, false),
        sheet(c.sheet, c.interactive.then_some(c.dialog)),
        over,
    ))
}

/// An opaque `Surface` box over the lower 60% of the root (the system bars included), with its
/// content, while `shown` holds; an empty box that draws nothing otherwise. Absolute: it is
/// placed in the root's padding box, so the safe area does not move it. Its "Done" button sets
/// `opens` to true when there is one.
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
