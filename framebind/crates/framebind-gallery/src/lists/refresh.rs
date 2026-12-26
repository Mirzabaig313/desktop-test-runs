//! The Pull to refresh screen: a [`virtual_list`] of the List page's rows (the title and
//! subtitle) that refreshes when it is pulled down at its top, and a line that counts the
//! refreshes that ended, with a button that starts one without the gesture (the way for a
//! keyboard). A refresh here loads nothing: it lasts [`REFRESH_DEMO_MS`].
//!
//! One tree for both layouts, as the page that opens it.

use framebind_core::{Align, Signal, View, after, effect, memo, signal};
use framebind_widgets::{
    ButtonVariant, SPACE, button, caption, column, list_row, refresh, row, spacer, virtual_list,
};

use crate::list::rows_by_height;
use crate::list_data::{self, ITEMS};
use crate::{Gallery, top_bar};

/// The Lists page's row for the screen, and the bar's title.
pub(super) const LABEL: &str = "Pull to refresh";
/// The row's line under its label.
pub(super) const SUBTITLE: &str = "10,000 rows, pulled down at the top";

/// How long a refresh lasts, in ms.
pub(crate) const REFRESH_DEMO_MS: u32 = 1_500;

/// The refreshes of the screen: whether one runs, and how many ended.
#[derive(Clone, Copy)]
struct Refreshes {
    running: Signal<bool>,
    ended: Signal<u32>,
}

impl Refreshes {
    /// Made in the screen's scope, and so is the timer that ends a refresh: a font scale change
    /// builds the list again and leaves both.
    fn new() -> Refreshes {
        let (running, ended) = (signal(false), signal(0));
        effect(move || {
            if running.get() {
                after(REFRESH_DEMO_MS, move || {
                    ended.update(|n| *n += 1);
                    running.set(false);
                });
            }
        });
        Refreshes { running, ended }
    }

    /// Starts a refresh, unless one runs.
    fn start(self) {
        if !self.running.get_untracked() {
            self.running.set(true);
        }
    }
}

/// The screen, in its own scope (the refreshes and the offset live in it).
pub(super) fn screen(g: Gallery) -> impl View {
    let refreshes = Refreshes::new();
    let offset = signal(0.0_f32);
    column((
        top_bar(g, LABEL),
        status(refreshes),
        rows_by_height(offset, move |height| {
            virtual_list(|| ITEMS as usize, height, item)
                .refresh(
                    refresh(move || refreshes.start()).refreshing(move || refreshes.running.get()),
                )
                .under_bars()
        }),
    ))
    .grow(1.0)
}

/// The count of the refreshes that ended, and the button.
fn status(refreshes: Refreshes) -> impl View {
    row((
        caption(move || format!("Refreshed {} times", refreshes.ended.get())),
        spacer(),
        button("Refresh now")
            .variant(ButtonVariant::Tonal)
            .enabled(memo(move || !refreshes.running.get()))
            .on_tap(move || refreshes.start()),
    ))
    .align(Align::Center)
    .padding_xy(SPACE.l, SPACE.s)
}

/// Row `index`, the List page's row number `index + 1`.
fn item(index: usize) -> impl View {
    let id = u32::try_from(index).map_or(u32::MAX, |i| i.saturating_add(1));
    list_row(list_data::title(id)).subtitle(list_data::subtitle(id))
}
