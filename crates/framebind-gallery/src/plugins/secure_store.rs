//! The Secure store card: the secure store plugin (`framebind-plugin-secure-store`, channel
//! `framebind.secure_store`) driven from buttons, with one made-up value of this file.
//!
//! The value read back is shown in a read-only secret field: bullets until the eye is pressed. It is
//! shown only when it is the value this card stores. On Windows and Linux any program of the user can
//! put another one in its place, so anything else is named and never shown.
//!
//! The strength starts at "App", which stores nothing on Windows and Linux: a weaker store
//! is a person's choice here too. Each call runs on a pool thread ([`framebind_core::spawn`]) and
//! brings back what the store says of its protection. No call is made before a tap: on Linux a call
//! can start the user's keyring.

use std::rc::Rc;

use framebind_core::plugin::CancelToken;
use framebind_core::{EditBuffer, LiveRegion, Signal, View, memo, signal, untrack};
use framebind_plugin_secure_store::{
    KeyHolder, Readers, Secret, SecureStore, SecureStoreError, StoreSecurity,
};
use framebind_widgets::{
    ButtonVariant, SPACE, button, caption, card, column, row, secret_field, segment, segmented,
    text,
};

use super::platform::rebuilt;
use super::{Calls, WAITING};
use crate::card_header;

/// The made-up value the card stores, and its name in the store.
pub(crate) const SAMPLE: &str = "made-up value 4711";
const NAME: &str = "gallery-sample";

/// Which store a press uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    AppOnly,
    AnyStrength,
    InHardware,
}

/// The choices in the order of the control, which starts on the first.
const CHOICES: [(Asked, &str); 3] = [
    (Asked::AppOnly, "App"),
    (Asked::AnyStrength, "Any"),
    (Asked::InHardware, "Chip"),
];

impl Asked {
    fn store(self) -> SecureStore {
        match self {
            Asked::AppOnly => SecureStore::app_only(),
            Asked::AnyStrength => SecureStore::any_strength(),
            Asked::InHardware => SecureStore::any_strength().in_hardware(),
        }
    }

    /// The choice in a sentence.
    fn words(self) -> &'static str {
        match self {
            Asked::AppOnly => "Store only where no other program of yours can read it",
            Asked::AnyStrength => "Store with whatever protection this system has",
            Asked::InHardware => "Store only where hardware holds the key",
        }
    }
}

/// What a button asks of the store.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Store,
    Read,
    Delete,
    Clear,
    Unlock,
    /// Only what the store says of its protection.
    Look,
}

/// What came of it.
enum Answer {
    Done(&'static str),
    /// The card's own value, read back.
    Found(Secret),
    Refused(SecureStoreError),
}

/// An answer, and what the store says of its protection; `None` where it was not asked.
struct Told {
    answer: Answer,
    security: Option<Result<StoreSecurity, SecureStoreError>>,
}

/// Pool thread: does `action`, then asks for the protection, but not of a store that does not
/// answer now, which would hold the thread a second time.
fn tell(store: &SecureStore, action: Action, token: &CancelToken) -> Told {
    let answer = answer(store, action, token).unwrap_or_else(Answer::Refused);
    let is_silent = matches!(
        answer,
        Answer::Refused(
            SecureStoreError::Busy
                | SecureStoreError::TimedOut
                | SecureStoreError::Cancelled
                | SecureStoreError::Closed
        )
    );
    Told {
        answer,
        security: (!is_silent).then(|| store.security(token)),
    }
}

fn answer(
    store: &SecureStore,
    action: Action,
    token: &CancelToken,
) -> Result<Answer, SecureStoreError> {
    Ok(match action {
        Action::Store => {
            store.put(NAME, SAMPLE.as_bytes(), token)?;
            Answer::Done("Stored")
        }
        Action::Read => match store.get(NAME, token)? {
            None => Answer::Done("The store that answers now has no such value"),
            Some(secret) if secret.expose() == SAMPLE.as_bytes() => Answer::Found(secret),
            Some(_) => Answer::Done("Not shown: what is stored is not this card's value"),
        },
        Action::Delete if store.delete(NAME, token)? => Answer::Done("Deleted"),
        Action::Delete => Answer::Done("Nothing was stored"),
        Action::Clear => {
            store.clear(token)?;
            Answer::Done("The store is empty")
        }
        Action::Unlock => {
            store.unlock(token)?;
            Answer::Done("The store is open")
        }
        Action::Look => Answer::Done("The store answered"),
    })
}

/// What the card's parts share.
#[derive(Clone)]
struct StoreCard {
    calls: Rc<Calls>,
    asked: Signal<Asked>,
    outcome: Signal<&'static str>,
    protection: Signal<String>,
    /// The value read back, in a buffer that wipes itself; empty while there is none to show.
    value: Signal<EditBuffer>,
}

impl StoreCard {
    /// Asks the store of the chosen strength. A press while a call runs cancels it; the value on
    /// screen goes at once.
    fn ask(&self, action: Action) {
        let asked = self.asked.get_untracked();
        let store = asked.store();
        self.forget_value();
        self.outcome.set(WAITING);
        let shown = self.clone();
        let work = move |token: CancelToken| tell(&store, action, &token);
        if !self
            .calls
            .spawn_newest(work, move |told| shown.show(told, asked))
        {
            self.outcome.set("The call could not start");
        }
    }

    fn show(&self, told: Told, asked: Asked) {
        self.outcome.set(match told.answer {
            Answer::Done(words) => words,
            Answer::Refused(error) => refusal_words(error, asked),
            Answer::Found(secret) => self.show_value(&secret),
        });
        if let Some(security) = told.security {
            self.protection.set(match security {
                Ok(security) => protection_words(security),
                Err(error) => format!("Not known. {}", refusal_words(error, asked)),
            });
        }
    }

    fn show_value(&self, secret: &Secret) -> &'static str {
        match std::str::from_utf8(secret.expose()) {
            Ok(value) => {
                self.value.update(|buffer| buffer.set_text(value));
                "Read back, as it was stored"
            }
            Err(_) => "Not shown: it is no text",
        }
    }

    fn has_value(&self) -> bool {
        self.value.with(|buffer| !buffer.text().is_empty())
    }

    /// Wipes the value on screen.
    fn forget_value(&self) {
        if untrack(|| self.has_value()) {
            self.value
                .update(|buffer| *buffer = EditBuffer::new_secret());
        }
    }
}

/// The card.
pub(crate) fn secure_store_card() -> impl View {
    let state = StoreCard {
        calls: Calls::scoped(),
        asked: signal(Asked::AppOnly),
        outcome: signal("Nothing asked"),
        protection: signal("Not asked. Each button asks this system".to_owned()),
        value: signal(EditBuffer::new_secret()),
    };
    let (outcome, protection, value) = (state.outcome, state.protection, state.value);
    let read_back = state.clone();
    // Only whether there is one: the caret and the selection are in the same buffer, and a field
    // built again for each of them would mask the value and lose the focus.
    let has_value = memo(move || read_back.has_value());
    card((
        card_header("Secure store", "a made-up value"),
        strength_part(state.clone()),
        row((
            action_button("Store the value", &state, Action::Store),
            action_button("Read it back", &state, Action::Read).variant(ButtonVariant::Tonal),
            action_button("Delete it", &state, Action::Delete).variant(ButtonVariant::Tonal),
            action_button("Clear the store", &state, Action::Clear).variant(ButtonVariant::Tonal),
            action_button("Unlock the store", &state, Action::Unlock).variant(ButtonVariant::Tonal),
            action_button("Who can read it?", &state, Action::Look).variant(ButtonVariant::Tonal),
        ))
        .wrap()
        .gap(SPACE.s),
        // No gap of the column's own, which would show while there is no value.
        column((
            text(move || outcome.get().to_owned())
                .name("Secure store result")
                .live(LiveRegion::Polite),
            rebuilt(move || {
                has_value.get().then(|| -> Box<dyn View> {
                    let field = secret_field(value)
                        .placeholder("Value read back")
                        .reveal_label("Show the value")
                        .read_only(|| true);
                    Box::new(column((field,)).padding_xy(0.0, SPACE.s))
                })
            }),
        )),
        text(move || protection.get())
            .name("Secure store protection")
            .live(LiveRegion::Polite),
    ))
    .gap(SPACE.s)
}

fn action_button(
    label: &'static str,
    state: &StoreCard,
    action: Action,
) -> framebind_widgets::Button {
    let state = state.clone();
    button(label).on_tap(move || state.ask(action))
}

/// The strength of the next call, and what it asks for in a sentence.
fn strength_part(state: StoreCard) -> impl View {
    let asked = state.asked;
    column((
        segmented(CHOICES.map(|(_, name)| segment(name)))
            .selected(move || {
                let now = asked.get();
                CHOICES.iter().position(|(c, _)| *c == now).unwrap_or(0)
            })
            .on_change(move |index| {
                if let Some((choice, _)) = CHOICES.get(index) {
                    asked.set(*choice);
                }
            })
            .label("Secure store strength"),
        caption(move || asked.get().words().to_owned()),
    ))
    .gap(SPACE.s)
}

/// Who can read the value on this system, and where its key is.
fn protection_words(security: StoreSecurity) -> String {
    let readers = match security.readers {
        Readers::ThisApp => "Only this app can read it.",
        Readers::AnyProgramOfTheUser => "Any program that you run can read and replace it.",
        // `Readers` may grow.
        _ => "Who can read it is not known.",
    };
    let key = match security.key {
        KeyHolder::StrongBox => "Its key is in the phone's security chip.",
        KeyHolder::TrustedEnvironment => "Its key is in the protected part of the processor.",
        KeyHolder::SecureEnclave => "Its key is in the Secure Enclave.",
        KeyHolder::Tpm => "Its key is in the PC's security chip.",
        KeyHolder::Software => "Its key is held by software of the system.",
        KeyHolder::SignInPassword => "Its key comes from your sign-in password.",
        KeyHolder::NotMade => "There is no key: the first value stored makes it.",
        // `Unknown`, and a holder the plugin gains later.
        _ => "The system does not say where its key is.",
    };
    format!("{readers} {key}")
}

/// Why the store did not do it, in plain words. The store's errors hold no name and no value.
pub(crate) fn refusal_words(error: SecureStoreError, asked: Asked) -> &'static str {
    match error {
        SecureStoreError::TooWeak if asked == Asked::AppOnly => {
            "Refused: other programs of yours could read it here, so nothing was stored or read"
        }
        SecureStoreError::TooWeak => "Refused: it is kept in a weaker way than you asked for",
        SecureStoreError::NoHardware => {
            "Refused: no hardware of this device can hold the key, so nothing was stored or read"
        }
        SecureStoreError::KeyLost => {
            "The key cannot be used, so the value cannot be read. Nothing was deleted"
        }
        SecureStoreError::Corrupt => "The stored value is damaged. Nothing was deleted",
        SecureStoreError::Locked => "The store is locked. Unlock it, or the device, and try again",
        SecureStoreError::NotSigned => {
            "This build is not signed with a provisioning profile, so it has no keychain"
        }
        SecureStoreError::Refused => "You did not unlock the store",
        SecureStoreError::Unavailable => "No secure store answers here now",
        SecureStoreError::Io => "The store's files could not be read or written",
        SecureStoreError::UnknownVersion => "A newer version of the gallery stored it",
        SecureStoreError::Full => "The store is full",
        SecureStoreError::Busy => "An earlier call still runs. Try again in a moment",
        SecureStoreError::TimedOut => "The store did not answer in time",
        SecureStoreError::Cancelled => "Cancelled",
        SecureStoreError::Closed => "The app is closing",
        // The card's own name and value keep the store's rules, so what is left is an error the
        // plugin gains later.
        _ => "The store refused",
    }
}
