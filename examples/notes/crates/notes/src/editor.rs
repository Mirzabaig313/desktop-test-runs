//! One note: its title, its text and its password.

use framebind_core::{
    BackEvent, BuildCx, EditBuffer, ElementId, Signal, Timer, View, after, effect, on_cleanup,
    signal, untrack,
};
use framebind_widgets::{
    caption, dialog, icons, scaffold, show_snackbar, show_when, text, text_field, top_bar,
};

use crate::App;
use crate::book::Kept;
use crate::list::failed_notice;
use crate::note::{MAX_TEXT_BYTES, MAX_TITLE_BYTES, Note, NoteId};
use crate::password_part::PasswordPart;

/// A change is saved when the typing pauses for this long.
const PAUSE_MS: u32 = 300;

const MIN_TEXT_LINES: u32 = 6;

#[derive(Clone, Copy)]
struct Editor {
    app: App,
    id: NoteId,
    title: Signal<EditBuffer>,
    text: Signal<EditBuffer>,
    password: PasswordPart,
    pause: Signal<Option<Timer>>,
    asks_to_leave: Signal<bool>,
    asks_to_delete: Signal<bool>,
    asks_to_delete_note_only: Signal<bool>,
    /// Why the password could not be deleted.
    refusal: Signal<String>,
}

pub(crate) fn screen(app: App, id: NoteId) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let foreground = cx.env().foreground;
        let editor = Editor::open(app, id, foreground);
        effect(move || {
            if !foreground.get() {
                untrack(|| editor.save());
                editor.password.forget_shown();
                // A window that closes would wait for the user to unlock the store.
                editor.password.cancel_unlock();
            }
        });
        on_cleanup(move || editor.close());
        editor.view().build(cx)
    }
}

impl Editor {
    fn open(app: App, id: NoteId, foreground: Signal<bool>) -> Editor {
        let (title, text) = app
            .book
            .with_note(id, |note| (note.title.clone(), note.text.clone()))
            .unwrap_or_default();
        Editor {
            app,
            id,
            title: signal(EditBuffer::new(&title).with_max_len(MAX_TITLE_BYTES)),
            text: signal(EditBuffer::new(&text).with_max_len(MAX_TEXT_BYTES)),
            password: PasswordPart::new(app, id, foreground),
            pause: signal(None),
            asks_to_leave: signal(false),
            asks_to_delete: signal(false),
            asks_to_delete_note_only: signal(false),
            refusal: signal(String::new()),
        }
    }

    fn view(self) -> impl View {
        let password: Box<dyn View> = if self.app.book.kept.get_untracked() == Kept::Yes {
            Box::new(self.password.view())
        } else {
            Box::new(caption(
                "A password cannot be kept here, since your notes are not saved.",
            ))
        };
        scaffold((
            failed_notice(self.app.book),
            text_field(self.title)
                .placeholder("Title")
                .on_change(move |_| self.save_soon()),
            text_field(self.text)
                .placeholder("Text")
                .multiline(MIN_TEXT_LINES, None)
                .on_change(move |_| self.save_soon()),
            password,
        ))
        .scroll()
        .top_bar(
            top_bar("Note")
                .back(self.app.nav)
                .on_back(move || {
                    let asks = untrack(|| self.password.is_unsaved());
                    self.asks_to_leave.set(asks);
                    asks
                })
                .icon_button(icons::TRASH, "Delete note", move || {
                    self.asks_to_delete.set(true);
                }),
        )
        .overlay(self.back_guard())
        .overlay(self.leave_dialog())
        .overlay(self.delete_dialog())
        .overlay(self.note_only_dialog())
        .snackbars()
    }

    /// Takes the system's Back while a typed password would be lost. It is there only then, since
    /// it stands in for the navigator's own Back and its animation.
    fn back_guard(self) -> impl View {
        let guard = move || {
            move |cx: &mut BuildCx| -> ElementId {
                let e = cx.element();
                cx.on_back(e, signal(true), move |event| {
                    if event == BackEvent::Invoked {
                        self.asks_to_leave.set(true);
                    }
                    true
                });
                e
            }
        };
        show_when(move || self.password.is_unsaved(), guard)
    }

    fn leave_dialog(self) -> impl View {
        dialog(
            self.asks_to_leave,
            "Leave without saving the password?",
            text("What you typed is gone then."),
        )
        .button("Stay", || {})
        .button("Leave", move || {
            self.app.nav.pop();
        })
    }

    fn delete_dialog(self) -> impl View {
        dialog(
            self.asks_to_delete,
            "Delete this note?",
            text("Its text and its password are gone for good."),
        )
        .button("Cancel", || {})
        .button("Delete", move || self.delete())
    }

    fn note_only_dialog(self) -> impl View {
        let words = move || {
            let why = self.refusal.get();
            format!(
                "Its password could not be deleted. {why} If you delete the note only, the \
                 password may stay in the secure storage."
            )
        };
        dialog(
            self.asks_to_delete_note_only,
            "The note was not deleted",
            text(words),
        )
        .button("Keep the note", || {})
        .button("Delete the note only", move || self.delete_note())
    }

    fn save_soon(self) {
        if let Some(earlier) = self.pause.get_untracked() {
            earlier.cancel();
        }
        self.pause.set(Some(after(PAUSE_MS, move || self.save())));
    }

    fn save(self) {
        let title = self.title.with(|title| title.text().to_owned());
        let text = self.text.with(|text| text.text().to_owned());
        self.app.book.edit(self.id, move |note| {
            note.title = title;
            note.text = text;
        });
    }

    /// Runs when the screen goes, whichever way the user leaves it.
    fn close(self) {
        self.password.cancel_unlock();
        self.save();
        if self.app.book.with_note(self.id, Note::is_blank) == Some(true) {
            self.app.book.delete(self.id);
        }
    }

    /// The password goes first. If it cannot be deleted, the note stays.
    fn delete(self) {
        let refused = move |why: &'static str| {
            if self.refusal.try_set(why.to_owned()).is_some() {
                self.asks_to_delete_note_only.set(true);
            } else {
                show_snackbar(format!("The note was not deleted. {why}"));
            }
        };
        self.password
            .delete_then(move || self.delete_note(), refused);
    }

    fn delete_note(self) {
        self.app.book.delete(self.id);
        if self.title.is_alive() {
            self.app.nav.pop();
        }
    }
}
