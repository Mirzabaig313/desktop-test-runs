//! Notes: a small app with a list, an editor and a settings screen.
//!
//! Notes are plain files in the app's own folder. A note's password goes only to the system's
//! secure storage, through `framebind-plugin-secure-store`.
#![forbid(unsafe_code)]

mod book;
mod editor;
mod list;
mod note;
mod password_part;
mod passwords;
mod preferences;
mod search;
mod settings_screen;
mod storage;
mod switched;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use framebind_core::{BuildCx, ElementId, Signal, View, app_folders, signal};
use framebind_widgets::{ColorRole, Navigator, column, empty_state, navigator, window_bar};

use book::NoteBook;
use passwords::Stores;
use preferences::Preferences;
use storage::AlreadyOpen;
use switched::switched;

/// The app's name, and the title of its window.
pub const NAME: &str = "Notes";

/// The app on a system that gives it a folder: Android, Linux and Windows.
pub fn app() -> impl View {
    app_in(app_folders().map(|folders| folders.no_backup().to_owned()))
}

/// The app with its files in `folder`, which has to exist. With `None` nothing is kept, and the
/// app says so.
pub fn app_in(folder: Option<PathBuf>) -> impl View {
    // Counts the starts: the first, and each "Try again" beside another copy.
    let starts = signal(0_u32);
    column((
        column((switched(
            move || starts.get(),
            move |_| match folder.as_deref().map(storage::lock).transpose() {
                Ok(lock) => {
                    // It belongs to the app now, and closes with it.
                    signal(lock);
                    Box::new(screens(folder.as_deref()))
                }
                Err(AlreadyOpen) => Box::new(already_open(starts)),
            },
        ),))
        .grow(1.0)
        .safe_area(),
        // Shows only where the app draws its window's frame, as on GNOME.
        window_bar(NAME),
    ))
    .grow(1.0)
    .background(ColorRole::Background)
}

fn already_open(starts: Signal<u32>) -> impl View {
    empty_state("Notes is already open")
        .message("Go on in the window that is open, or close it.")
        .button("Try again", move || starts.update(|n| *n += 1))
}

/// What every screen gets.
#[derive(Clone, Copy)]
struct App {
    nav: Navigator,
    book: NoteBook,
    stores: Stores,
    preferences: Preferences,
}

fn screens(folder: Option<&Path>) -> impl View + use<> {
    let folder = folder.map(Path::to_owned);
    move |cx: &mut BuildCx| -> ElementId {
        let preferences = Preferences::open(folder.as_deref(), cx.env());
        let book = NoteBook::open(folder.map(|folder| folder.join("notes")));
        let stores = Stores::new();
        let (_, screens) = navigator(move |nav| {
            list::screen(App {
                nav,
                book,
                stores,
                preferences,
            })
        });
        screens.build(cx)
    }
}
