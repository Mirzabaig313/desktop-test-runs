//! S7, a transition: a navigator whose root is the card feed, and the text page it pushes.

use std::rc::Rc;

use framebind_core::{BuildCx, ElementId, Signal, View, signal};
use framebind_widgets::{Navigator, navigator, navigator_with_blended_dim};

use super::{Controls, feed, root, text_page};

/// The navigator, its handle in `c.nav` for [`Step::Push`](super::Step::Push). When
/// `c.interactive` holds, each card's "Open" button pushes the text page. When `c.blended_dim`
/// holds the navigator draws its dim as a black layer over the page below.
pub(super) fn page(c: Controls) -> impl View {
    move |cx: &mut BuildCx| {
        let first_screen = move |nav| {
            let on_open = c.interactive.then(|| opens_text_page(nav));
            feed::page_opening(signal(0.0), false, on_open)
        };
        // Each branch builds its own view type, so the default start allocates no box for it.
        if c.blended_dim {
            mount(c.nav, navigator_with_blended_dim(first_screen), cx)
        } else {
            mount(c.nav, navigator(first_screen), cx)
        }
    }
}

/// Keeps the navigator's handle in `slot` and builds the scene's root around its screens.
fn mount(
    slot: Signal<Option<Navigator>>,
    (nav, screens): (Navigator, impl View + 'static),
    cx: &mut BuildCx,
) -> ElementId {
    slot.set(Some(nav));
    root((screens,)).build(cx)
}

/// What a card's "Open" runs: pushes the text page on `nav`.
fn opens_text_page(nav: Navigator) -> feed::OnOpen {
    Rc::new(move || nav.push(pushed))
}

/// The page [`Step::Push`](super::Step::Push) pushes: the text page at its top.
pub(super) fn pushed() -> Box<dyn View> {
    Box::new(text_page::page(signal(0.0)))
}
