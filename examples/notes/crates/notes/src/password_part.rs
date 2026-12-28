//! The password of a note, in its editor.
//!
//! A password is read from the secure storage only when the user asks for it. In memory it is in
//! buffers that wipe themselves, and they go when the editor closes.

use framebind_core::plugin::{CancelToken, Zeroizing};
use framebind_core::{
    BuildCx, EditBuffer, ElementId, EnterAction, Signal, View, clipboard_copy, memo, signal,
};
use framebind_plugin_secure_store::SecureStoreError;
use framebind_widgets::{
    Button, ButtonVariant, SPACE, TypeRole, button, caption, card, column, notice, row,
    secret_field, show_snackbar, show_when, text,
};

use crate::App;
use crate::note::{NoteId, Protection};
use crate::passwords::{
    Action, COPIED, LOST, MAX_PASSWORD_BYTES, NOT_A_PASSWORD, NOT_MARKED, NOT_VISIBLE,
    may_have_stored, password_in, reason, refusal, secret_name, typed_bytes,
};
use crate::switched::switched;

/// What the button in the message does.
#[derive(Clone, Copy, PartialEq)]
enum Offer {
    Nothing,
    SaveAnyway,
    Unlock,
    CancelUnlock,
}

struct Message {
    words: String,
    offer: Offer,
}

#[derive(Clone, Copy)]
pub(crate) struct PasswordPart {
    app: App,
    id: NoteId,
    foreground: Signal<bool>,
    /// What the user types. It stays until it is certainly saved.
    typed: Signal<EditBuffer>,
    /// The stored password. Empty until the user asks for it.
    shown: Signal<EditBuffer>,
    is_saving: Signal<bool>,
    /// Cancels the unlock that waits for the user.
    unlock: Signal<Option<CancelToken>>,
    message: Signal<Option<Message>>,
}

impl PasswordPart {
    pub(crate) fn new(app: App, id: NoteId, foreground: Signal<bool>) -> PasswordPart {
        PasswordPart {
            app,
            id,
            foreground,
            typed: signal(empty()),
            shown: signal(empty()),
            is_saving: signal(false),
            unlock: signal(None),
            message: signal(None),
        }
    }

    /// Whether leaving the editor would lose a typed password.
    pub(crate) fn is_unsaved(self) -> bool {
        !self.is_saving.get() && !is_empty(self.typed)
    }

    pub(crate) fn forget_shown(self) {
        self.shown.set(empty());
    }

    fn protection(self) -> Option<Protection> {
        self.app.book.password(self.id)
    }

    /// Runs `work` on a worker thread, one call at a time. `done` runs in the app's scope, also
    /// when the editor closed meanwhile.
    fn call<T: Send + 'static>(
        self,
        work: impl FnOnce() -> Result<T, SecureStoreError> + Send + 'static,
        done: impl FnOnce(Result<T, SecureStoreError>) + Clone + 'static,
    ) {
        let is_busy = self.app.stores.is_busy;
        if is_busy.get_untracked() {
            return done(Err(SecureStoreError::Busy));
        }
        is_busy.set(true);
        self.message.try_set(None);
        let refused = done.clone();
        let is_started = self.app.book.spawn(work, move |answer| {
            is_busy.set(false);
            done(answer);
        });
        if !is_started {
            is_busy.set(false);
            refused(Err(SecureStoreError::Busy));
        }
    }

    /// Asks first whether there is a store that answers. Without one a mark on the note would stay,
    /// since only a store that answers can remove a password.
    fn save(self, protection: Protection) {
        if is_empty(self.typed) || self.is_saving.get_untracked() {
            return;
        }
        let Some(password) = self.typed.with(|typed| typed_bytes(typed.text())) else {
            return self.say(NOT_VISIBLE, Offer::Nothing);
        };
        self.message.set(None);
        self.is_saving.set(true);
        let store = self.app.stores.at(protection);
        let ask = move || store.security(&CancelToken::new());
        self.call(ask, move |answer| match answer {
            Ok(_) => self.mark_and_put(protection, password),
            Err(error) => {
                self.is_saving.try_set(false);
                self.refuse(Action::FindStore, error);
            }
        });
    }

    /// Marks the note, waits until the mark is on the disk, and then stores the password. So the
    /// store never holds a password that no note knows of.
    fn mark_and_put(self, protection: Protection, password: Zeroizing<Vec<u8>>) {
        let before = self.protection();
        let (store, name) = (self.app.stores.at(protection), secret_name(self.id));
        let put = move || store.put(&name, &password, &CancelToken::new());
        self.app.book.edit_then(
            self.id,
            |note| note.password = Some(protection),
            move |is_written| {
                if is_written {
                    self.call(put, move |answer| self.saved(answer, before));
                } else {
                    self.is_saving.try_set(false);
                    self.mark(before);
                    self.say(NOT_MARKED, Offer::Nothing);
                }
            },
        );
    }

    fn saved(self, answer: Result<(), SecureStoreError>, before: Option<Protection>) {
        self.is_saving.try_set(false);
        match answer {
            Ok(()) => {
                self.typed.try_set(empty());
            }
            Err(error) => {
                if !may_have_stored(error) {
                    self.mark(before);
                }
                self.refuse(Action::Save, error);
            }
        }
    }

    fn mark(self, protection: Option<Protection>) {
        self.app
            .book
            .edit(self.id, |note| note.password = protection);
    }

    /// Reads the password and hands it to `take`, unless the user left the editor or the app.
    fn read_then(self, take: impl FnOnce(&str) + Clone + 'static) {
        let Some(protection) = self.protection() else {
            return;
        };
        let (store, name) = (self.app.stores.at(protection), secret_name(self.id));
        let get = move || store.get(&name, &CancelToken::new());
        self.call(get, move |answer| match answer {
            _ if !self.shown.is_alive() || !self.foreground.get_untracked() => {}
            Ok(Some(secret)) => match password_in(&secret) {
                Some(password) => take(password),
                None => self.say(NOT_A_PASSWORD, Offer::Nothing),
            },
            Ok(None) => self.say(LOST, Offer::Nothing),
            Err(error) => self.refuse(Action::Read, error),
        });
    }

    fn show(self) {
        self.read_then(move |password| self.shown.update(|shown| shown.set_text(password)));
    }

    fn copy(self) {
        self.read_then(move |password| {
            clipboard_copy(password, true);
            self.say(COPIED, Offer::Nothing);
        });
    }

    fn remove(self) {
        self.delete(|| {}, move |error| self.refuse(Action::Remove, error));
    }

    /// Deletes the password, if there is one, and then runs `then`, or `refused` with the reason.
    pub(crate) fn delete_then(
        self,
        then: impl FnOnce() + Clone + 'static,
        refused: impl FnOnce(&'static str) + Clone + 'static,
    ) {
        if self.protection().is_none() {
            then();
        } else {
            self.delete(then, move |error| refused(reason(error)));
        }
    }

    fn delete(
        self,
        then: impl FnOnce() + Clone + 'static,
        refused: impl FnOnce(SecureStoreError) + Clone + 'static,
    ) {
        // Any store deletes, however the password is protected.
        let store = self.app.stores.at(Protection::AppOnly);
        let name = secret_name(self.id);
        let delete = move || store.delete(&name, &CancelToken::new());
        self.call(delete, move |answer| match answer {
            Ok(_) => {
                self.mark(None);
                self.shown.try_set(empty());
                then();
            }
            Err(error) => refused(error),
        });
    }

    /// On Linux the system asks the user for the keyring's password, and waits without an end.
    fn unlock(self) {
        self.cancel_unlock();
        let token = CancelToken::new();
        self.unlock.set(Some(token.clone()));
        self.say("Waiting for you to unlock it.", Offer::CancelUnlock);
        let store = self.app.stores.at(Protection::AnyProgram);
        let work = {
            let token = token.clone();
            move || store.unlock(&token)
        };
        let is_started = self.app.book.spawn(work, move |answer| match answer {
            _ if token.is_cancelled() => {}
            Ok(()) => self.say("Try again.", Offer::Nothing),
            Err(error) => self.refuse(Action::Unlock, error),
        });
        if !is_started {
            self.refuse(Action::Unlock, SecureStoreError::Busy);
        }
    }

    pub(crate) fn cancel_unlock(self) {
        if let Some(token) = self.unlock.get_untracked() {
            token.cancel();
            self.unlock.set(None);
            self.message.set(None);
        }
    }

    fn refuse(self, action: Action, error: SecureStoreError) {
        let offer = match error {
            SecureStoreError::TooWeak if action == Action::Save => Offer::SaveAnyway,
            SecureStoreError::Locked => Offer::Unlock,
            _ => Offer::Nothing,
        };
        self.say(refusal(action, error), offer);
    }

    /// Below the buttons, or at the bottom of the screen when the editor closed.
    fn say(self, words: impl Into<String>, offer: Offer) {
        let words = words.into();
        if self.message.is_alive() {
            self.message.set(Some(Message { words, offer }));
        } else {
            show_snackbar(words);
        }
    }

    pub(crate) fn view(self) -> impl View {
        let is_stored = move || self.protection().is_some() && !self.is_saving.get();
        // Beside a stored password too, while what was typed is not certainly saved.
        let is_typed = memo(move || self.protection().is_none() || !is_empty(self.typed));
        card((
            text("Password").style(TypeRole::Headline),
            show_when(is_stored, move || self.stored_view()),
            show_when(
                move || is_typed.get() || self.is_saving.get(),
                move || self.typing_view(),
            ),
            show_when(
                move || self.message.with(Option::is_some),
                move || self.message_view(),
            ),
        ))
        .gap(SPACE.m)
    }

    fn typing_view(self) -> impl View {
        let save = move || self.save(Protection::AppOnly);
        column((
            secret_field(self.typed)
                .placeholder("Password")
                .read_only(move || self.is_saving.get())
                .on_enter(EnterAction::Done, save),
            row((self.action("Save password", save),)),
        ))
        .gap(SPACE.m)
    }

    fn stored_view(self) -> impl View {
        move |cx: &mut BuildCx| -> ElementId {
            // Where the system cannot clear a copied password, the app offers no copy.
            let can_copy = cx.env().secret_copies;
            let who = move || match self.protection() {
                Some(Protection::AnyProgram) => {
                    "In the system's secure storage. Other programs that you run can read and \
                     change it there."
                }
                _ => "In the system's secure storage. Only this app can read it there.",
            };
            column((
                caption(move || who().to_owned()),
                show_when(
                    move || !is_empty(self.shown),
                    move || {
                        secret_field(self.shown)
                            .placeholder("Stored password")
                            .read_only(|| true)
                    },
                ),
                row((
                    self.action("Read", move || self.show()),
                    show_when(
                        move || can_copy.get(),
                        move || self.action("Copy", move || self.copy()),
                    ),
                    self.action("Remove", move || self.remove()),
                ))
                .wrap()
                .gap(SPACE.s),
            ))
            .gap(SPACE.m)
            .build(cx)
        }
    }

    fn action(self, label: &'static str, run: impl FnMut() + 'static) -> Button {
        let is_busy = self.app.stores.is_busy;
        button(label)
            .variant(ButtonVariant::Tonal)
            .enabled(memo(move || !is_busy.get() && !self.is_saving.get()))
            .on_tap(run)
    }

    fn message_view(self) -> impl View {
        let words = move || {
            let words = |message: &Message| message.words.clone();
            self.message
                .with(|message| message.as_ref().map(words))
                .unwrap_or_default()
        };
        let offer = move || {
            let offer = |message: &Message| message.offer;
            self.message
                .with(|message| message.as_ref().map_or(Offer::Nothing, offer))
        };
        switched(offer, move |offer| {
            let notice = notice(words);
            Box::new(match offer {
                Offer::Nothing => notice,
                Offer::SaveAnyway => {
                    notice.button("Save anyway", move || self.save(Protection::AnyProgram))
                }
                Offer::Unlock => notice.button("Unlock", move || self.unlock()),
                Offer::CancelUnlock => notice.button("Cancel", move || self.cancel_unlock()),
            })
        })
    }
}

fn empty() -> EditBuffer {
    EditBuffer::new_secret().with_max_len(MAX_PASSWORD_BYTES)
}

fn is_empty(buffer: Signal<EditBuffer>) -> bool {
    buffer.with(|buffer| buffer.text().is_empty())
}
