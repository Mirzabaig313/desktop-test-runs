//! S2, the card feed, and S6, the same feed at rest with a spinner.

use std::rc::Rc;

use framebind_core::{Align, Signal, View};
use framebind_widgets::{
    ButtonVariant, ColorRole, Flex, SPACE, TypeRole, button, card, column, row, scroll_view,
    spacer, spinner, text,
};

/// The spinner's side, in dp, set on the spinner so the scene does not lean on the widget's
/// default (24 dp; `framebind-widgets` has no public constant for it).
pub(crate) const SPINNER_DP: f32 = 24.0;

/// How many cards the feed holds: enough to scroll past the screen at both configurations.
const CARDS: u32 = 12;

const FIRST_LINE: &str = "A first line of fixed fixture text, long enough to wrap once.";
const SECOND_LINE: &str = "A second line, shorter.";

/// What each card's "Open" button runs.
pub(super) type OnOpen = Rc<dyn Fn()>;

/// The feed, scrolled by `offset` (dp); with a spinner in the first card when `spinning`. The
/// "Open" buttons do nothing.
pub(crate) fn page(offset: Signal<f32>, spinning: bool) -> impl View {
    page_opening(offset, spinning, None)
}

/// [`page`], whose cards' "Open" buttons run `on_open` when there is one.
pub(super) fn page_opening(
    offset: Signal<f32>,
    spinning: bool,
    on_open: Option<OnOpen>,
) -> impl View {
    let cards: Vec<Flex> = (1..=CARDS)
        .map(|n| feed_card(n, spinning && n == 1, on_open.as_ref()))
        .collect();
    scroll_view((column(cards).gap(SPACE.m).padding(SPACE.l),)).offset(offset)
}

/// A card: a title, two lines of text and a button, with a spinner beside the button when
/// `spinning`. The button runs `on_open` when there is one.
fn feed_card(n: u32, spinning: bool, on_open: Option<&OnOpen>) -> Flex {
    let title = text(format!("Card {n}")).style(TypeRole::Headline);
    let first = text(FIRST_LINE).style(TypeRole::Body);
    let second = text(SECOND_LINE)
        .style(TypeRole::Body)
        .color(ColorRole::OnSurfaceMuted);
    let open = button("Open").variant(ButtonVariant::Tonal);
    let open = match on_open {
        Some(on_open) => {
            let on_open = Rc::clone(on_open);
            open.on_tap(move || on_open())
        }
        None => open,
    };
    if spinning {
        let actions = row((open, spacer(), spinner().size(SPINNER_DP)))
            .align(Align::Center)
            .gap(SPACE.s);
        card((title, first, second, actions))
    } else {
        card((title, first, second, row((open,))))
    }
}
