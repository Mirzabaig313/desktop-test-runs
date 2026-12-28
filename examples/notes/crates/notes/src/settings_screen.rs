//! The appearance and the look, and where the notes are.

use framebind_core::{Signal, View};
use framebind_widgets::{caption, labelled, scaffold, segment, segmented, text, top_bar};

use crate::App;
use crate::book::Kept;
use crate::preferences::{APPEARANCES, Choice, LOOKS};

pub(crate) fn screen(app: App) -> impl View {
    let preferences = app.preferences;
    let choices = move || {
        let words = if preferences.are_kept() {
            "The app keeps both choices for the next start."
        } else {
            "The choices are not kept. They hold until the app closes."
        };
        words.to_owned()
    };
    let notes = move || {
        let words = if app.book.kept.get() == Kept::Yes {
            "Notes are saved unencrypted on this device, and only passwords go to the system's \
             secure storage."
        } else {
            "Nothing is saved: your notes are gone when the app closes."
        };
        words.to_owned()
    };
    scaffold((
        choice(
            "Appearance",
            &APPEARANCES,
            preferences.appearance,
            move |place| preferences.choose_appearance(place),
        ),
        choice("Look", &LOOKS, preferences.look, move |place| {
            preferences.choose_look(place);
        }),
        caption(choices),
        labelled("Your notes", text(notes)),
    ))
    .scroll()
    .top_bar(top_bar("Settings").back(app.nav))
}

fn choice<T: 'static>(
    name: &'static str,
    choices: &'static [Choice<T>],
    chosen: Signal<usize>,
    choose: impl FnMut(usize) + 'static,
) -> impl View {
    let control = segmented(choices.iter().map(|(_, label, _)| segment(*label)))
        .selected(move || chosen.get())
        .on_change(choose)
        .label(name);
    labelled(name, control)
}
