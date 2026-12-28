//! The Pull to refresh screen: a [`virtual_list`] to pull down at its top. A button starts the same
//! refresh for a keyboard. The refresh loads nothing and only takes time.

use framebind_core::{Align, Signal, View, after, effect, memo, signal};
use framebind_widgets::{
    ButtonVariant, SPACE, button, caption, column, list_row, refresh, row, spacer, virtual_list,
};

use super::number_of;
use crate::list::rows_by_height;
use crate::list_data::{self, ITEMS};
use crate::{Gallery, top_bar};

pub(super) const LABEL: &str = "Pull to refresh";
pub(super) const SUBTITLE: &str = "10,000 rows, pulled down at the top";

/// How long a refresh lasts, in ms.
pub(crate) const REFRESH_DEMO_MS: u32 = 1_500;

/// Whether a refresh runs, and how many have ended.
#[derive(Clone, Copy)]
struct Refreshes {
    running: Signal<bool>,
    ended: Signal<u32>,
}

impl Refreshes {
    /// Call it in the screen's scope. The timer then outlives a list that is built again for a new
    /// font scale.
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

    fn start(self) {
        if !self.running.get_untracked() {
            self.running.set(true);
        }
    }
}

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

fn item(index: usize) -> impl View {
    let id = number_of(index);
    list_row(list_data::title(id)).subtitle(list_data::subtitle(id))
}
