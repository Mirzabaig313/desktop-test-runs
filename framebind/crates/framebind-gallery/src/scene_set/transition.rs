//! S7, a navigator with the card feed as its root and the text page to push.

use std::rc::Rc;

use framebind_core::{BuildCx, ElementId, Signal, View, signal};
use framebind_widgets::{Navigator, navigator, navigator_with_blended_dim};

use super::{Controls, feed, root, text_page};

pub(super) fn page(c: Controls) -> impl View {
    move |cx: &mut BuildCx| {
        let first_screen = move |nav| {
            let on_open = c.interactive.then(|| opens_text_page(nav));
            feed::page_opening(signal(0.0), false, on_open)
        };
        // The two navigators' screens have different types, so each branch builds its own.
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

fn opens_text_page(nav: Navigator) -> feed::OnOpen {
    Rc::new(move || nav.push(pushed))
}

pub(super) fn pushed() -> Box<dyn View> {
    Box::new(text_page::page(signal(0.0)))
}
