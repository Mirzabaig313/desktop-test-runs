//! The list of notes, with the search.

use framebind_core::{EditBuffer, Memo, Signal, View, memo, signal};
use framebind_widgets::{
    ColorRole, Notice, NoticeTone, SPACE, column, empty_state, icons, list_row, notice, scaffold,
    search_field, show_snackbar, show_when, spacer, top_bar, virtual_list,
};

use crate::book::{Kept, NoteBook};
use crate::note::{Note, NoteId};
use crate::search::{first_words, matches, row_label, row_title};
use crate::switched::switched;
use crate::{App, NAME, editor, settings_screen};

/// What a row's height counts as until the row is built, in dp.
const ROW_ESTIMATE: f32 = 64.0;

/// What fills the screen under the search field.
#[derive(Clone, Copy, PartialEq)]
enum Body {
    NoNotes,
    NothingFound,
    Rows,
}

pub(crate) fn screen(app: App) -> impl View {
    let is_opening = move || app.book.kept.get() == Kept::Opening;
    switched(is_opening, move |is_opening| {
        if is_opening {
            // No buttons yet: a note made now would be lost among those that are being read.
            Box::new(scaffold((spacer(),)).top_bar(top_bar(NAME).large()))
        } else {
            Box::new(opened(app))
        }
    })
}

fn opened(app: App) -> impl View {
    let book = app.book;
    let query = signal(EditBuffer::new(""));
    let found = memo(move || found_notes(book, query));
    let body = move || {
        if !found.with(Vec::is_empty) {
            Body::Rows
        } else if !book.notes.with(Vec::is_empty) {
            Body::NothingFound
        } else {
            Body::NoNotes
        }
    };
    scaffold((
        column((search_field(query).placeholder("Search notes"),)).padding_xy(SPACE.l, SPACE.s),
        notices(book),
        switched(body, move |body| match body {
            Body::NoNotes => Box::new(
                empty_state("No notes yet")
                    .icon(icons::FILE_TEXT)
                    .message("A note can keep a password too.")
                    .button("Write a note", move || new_note(app)),
            ),
            Body::NothingFound => {
                Box::new(empty_state("Nothing found").message("No title or text has these words."))
            }
            Body::Rows => Box::new(rows(app, found)),
        }),
    ))
    .top_bar(
        top_bar(NAME)
            .large()
            .icon_button(icons::SETTINGS, "Settings", move || {
                app.nav.push(move || settings_screen::screen(app));
            })
            .icon_button(icons::PLUS, "New note", move || new_note(app)),
    )
    .snackbars()
}

fn found_notes(book: NoteBook, query: Signal<EditBuffer>) -> Vec<NoteId> {
    query.with(|query| {
        book.notes.with(|notes| {
            let found = notes.iter().filter(|note| matches(note, query.text()));
            found.map(|note| note.id).collect()
        })
    })
}

fn new_note(app: App) {
    match app.book.create() {
        Some(id) => app.nav.push(move || editor::screen(app, id)),
        None => show_snackbar("There is no room for another note."),
    }
}

/// Builds only the rows in view, however many notes there are.
fn rows(app: App, found: Memo<Vec<NoteId>>) -> impl View {
    let id_at = move |index: usize| found.with(|found| found.get(index).copied());
    // The password is part of the key, so a row is built again with its lock when a note gets one.
    let key = move |index| id_at(index).map(|id| (id, app.book.password(id).is_some()));
    virtual_list(
        move || found.with(Vec::len),
        ROW_ESTIMATE,
        move |index| note_row(app, id_at(index).unwrap_or_default()),
    )
    .key(key)
    .measured()
}

fn note_row(app: App, id: NoteId) -> impl View {
    let read =
        move |words: fn(&Note) -> String| move || app.book.with_note(id, words).unwrap_or_default();
    let (icon, tile) = if app.book.password(id).is_some() {
        (icons::LOCK, ColorRole::TileOrange)
    } else {
        (icons::FILE_TEXT, ColorRole::TileBlue)
    };
    list_row(read(row_title))
        .subtitle(read(first_words))
        .label(read(row_label))
        .icon_tile(icon, tile)
        .truncate()
        .on_tap(move || app.nav.push(move || editor::screen(app, id)))
}

/// What the user has to know about the files.
fn notices(book: NoteBook) -> impl View {
    let kept = move || match book.kept.get() {
        Kept::Opening | Kept::Yes => "",
        Kept::NoFolder => {
            "This system gives the app no folder. What you write is gone when the app closes."
        }
        Kept::Unreadable => {
            "Your notes could not be read, and were not changed. What you write now is gone when the \
             app closes."
        }
    };
    let unread = move || match book.unread.with(Vec::len) {
        0 => String::new(),
        1 => "1 note could not be read. Its file was left as it is.".to_owned(),
        n => format!("{n} notes could not be read. Their files were left as they are."),
    };
    column((
        padded_when(
            move || !kept().is_empty(),
            move || danger(move || kept().to_owned()),
        ),
        padded_when(move || !unread().is_empty(), move || danger(unread)),
        failed_notice(book),
    ))
}

/// Shows while a change is not in its file. The editor has it too.
pub(crate) fn failed_notice(book: NoteBook) -> impl View {
    padded_when(
        move || book.has_failed(),
        move || {
            danger(|| "A change could not be written to this device.".to_owned())
                .button("Try again", move || book.try_again())
        },
    )
}

fn danger(words: impl Fn() -> String + 'static) -> Notice {
    notice(words).tone(NoticeTone::Danger)
}

fn padded_when(
    shown: impl Fn() -> bool + 'static,
    make: impl Fn() -> Notice + 'static,
) -> impl View {
    show_when(shown, move || {
        column((make(),)).padding_xy(SPACE.l, SPACE.s)
    })
}
