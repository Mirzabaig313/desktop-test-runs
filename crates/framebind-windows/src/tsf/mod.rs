//! Text input through the Text Services Framework (desktop spec §8.1): the window's text store,
//! where its calls go, and secure entry.
//!
//! **The store** is one COM object of the window's, which text services read and edit the
//! focused field through (`ITextStoreACP`, with `ITfContextOwnerCompositionSink`). It holds no
//! text. Its bookkeeping is [`store::TextStore`], kept in the shell's input
//! (`crate::input::WindowsInput`): the locks, the composing range, the text as the text
//! services know it, and the work it owes the window. Each of its methods is a function of
//! [`methods`] over the app's core and that bookkeeping, run by the window's state with the
//! client free (`WindowState::text_store`); every edit is checked there before it reaches the
//! app (`crate::tsf_map`). Offsets are UTF-16 units on both sides.
//!
//! **The order of calls.** A text service calls the store from inside a call of ours into the
//! Text Services Framework, or from its own window's messages, and the store's calls reach the
//! app. So nothing of the framework is called while the client runs: the app's requests become
//! [`TextWork`], which the window's state carries out through [`TextServicesPort`] once the
//! client returned, and a key goes to the keystroke manager before the client hears of it.
//!
//! **The focus.** The window has two document managers: the store's, whose one context is the
//! store, and an empty one, whose one context has no text store. [`TsfFocus`] says which one the window's focus is
//! associated with (`ITfThreadMgr::AssociateFocus`) and its input scope (`SetInputScope`): a
//! field gets the store's, with its kind's scope, and a new field gets a fresh context, so
//! nothing a text service kept of the field before reaches it.
//!
//! **Secure entry (rule 8).** A secret field ([`InputKind::holds_secret`]) gets the empty
//! document manager and the password scope: no text service has a text store to read, and no
//! key goes to the keystroke manager, so the keys arrive as `WM_CHAR` and go to the app as on a
//! window without text services. The store's bookkeeping owes the text services nothing of a
//! secret: no change, no length, no selection. Should a text service call the store all the
//! same, it finds an empty text it cannot change.
//!
//! **Keys.** While a field the store serves has the focus, each `WM_KEYDOWN` and `WM_KEYUP` goes
//! to the keystroke manager first ([`keys`]); one a text service eats goes no further, and the
//! characters Windows makes of it are dropped (`crate::keys::route`).
//!
//! **Panics.** Each method of the store runs inside the boundary guard: a panic answers
//! [`E_FAIL`], logs `panic=tsf_store`, and closes the window once the call returned
//! (`WindowState::store_method`).
//!
//! **On Windows** `win32` is the framework's side: the thread manager, the two document managers,
//! the context, the keystroke manager and `SetInputScope` (`win32::TextServices`, the window's
//! [`TextServicesPort`]), and the store's COM object (`win32::object`). A window whose framework
//! does not start writes `limit=text_services` and has [`NoTextServices`].

use framebind_core::{InputConfig, InputKind};

use crate::tsf_map::lock::Notices;

pub(crate) mod keys;
pub(crate) mod methods;
pub(crate) mod store;
#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the Text Services Framework's calls and the store's COM object"
)]
pub(crate) mod win32;

#[cfg(test)]
mod tests;

/// A method that failed for no reason the interface names: what a panic answers.
pub(crate) const E_FAIL: i32 = 0x8000_4005_u32.cast_signed();

/// The entry name of a panic in a method of the store: `panic=tsf_store`.
pub(crate) const STORE_ENTRY: &str = "tsf_store";

/// The window moved on the screen: the text services re-read where the field is.
pub(crate) const WM_MOVE: u32 = 0x0003;

/// The input scopes (`InputScope`, `inputscope.h`) a field's kind is told as.
const IS_DEFAULT: i32 = 0;
const IS_URL: i32 = 1;
const IS_EMAIL_SMTPEMAILADDRESS: i32 = 5;
const IS_NUMBER: i32 = 29;
const IS_PASSWORD: i32 = 31;

/// Which document manager the window's focus is associated with (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TsfFocus {
    /// No field has the focus: no document manager, and no key goes to a text service.
    Nothing,
    /// A field the store serves: the store's document manager, with this input scope.
    Field {
        /// The field's kind as an `InputScope`.
        scope: i32,
    },
    /// A secret field: the empty document manager, with the password scope.
    Secret,
}

impl TsfFocus {
    /// The focus for a field of `config`, as the keyboard is told it (`PlatformRequest::StartInput`
    /// carries the config a secret buffer already made a secret).
    pub(crate) fn of(config: &InputConfig) -> TsfFocus {
        if config.kind.holds_secret(false) {
            return TsfFocus::Secret;
        }
        TsfFocus::Field {
            scope: input_scope(config.kind),
        }
    }

    /// The window's input scope while this focus holds.
    pub(crate) fn input_scope(self) -> i32 {
        match self {
            TsfFocus::Nothing => IS_DEFAULT,
            TsfFocus::Field { scope } => scope,
            TsfFocus::Secret => IS_PASSWORD,
        }
    }

    /// Whether a field the store serves has the focus.
    pub(crate) fn is_field(self) -> bool {
        matches!(self, TsfFocus::Field { .. })
    }

    /// Whether `self` and `other` are on different document managers.
    pub(crate) fn changes_manager(self, other: TsfFocus) -> bool {
        std::mem::discriminant(&self) != std::mem::discriminant(&other)
    }
}

/// The input scope of a field of `kind`.
fn input_scope(kind: InputKind) -> i32 {
    match kind {
        InputKind::Text | InputKind::Multiline => IS_DEFAULT,
        InputKind::Email => IS_EMAIL_SMTPEMAILADDRESS,
        InputKind::Url => IS_URL,
        InputKind::Number => IS_NUMBER,
        InputKind::Secret { .. } => IS_PASSWORD,
    }
}

/// A new focus for the window's text services.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FocusChange {
    pub(crate) focus: TsfFocus,
    /// Another field than before, or another document manager: the store's context starts
    /// again, so the text services forget what they kept of the old field.
    pub(crate) fresh: bool,
}

/// What the window does with the text services once the client returned (module docs), in this
/// order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TextWork {
    pub(crate) focus: Option<FocusChange>,
    /// The app ended its composition on its own: the text services' compositions end too,
    /// with their text kept.
    pub(crate) end_compositions: bool,
    /// The app's own changes, for the store's sink.
    pub(crate) notices: Option<Notices>,
}

impl TextWork {
    pub(crate) fn is_empty(&self) -> bool {
        *self == TextWork::default()
    }
}

/// What the window's state asks of the Text Services Framework. Each call can call the store
/// back before it returns, so none is made while the client runs.
pub(crate) trait TextServicesPort {
    /// Takes the store's context away, if there is one: the field it was made for lost the
    /// focus. Called while the store serves no field, so nothing the framework or a text
    /// service calls meanwhile, through the old context, reaches the new field.
    fn leave_field(&self);
    /// Associates the window's focus with the document manager of `focus` and sets its input
    /// scope; with `fresh`, the store's context starts again first. False when the framework
    /// refused a step: the window keeps what it told before.
    fn set_focus(&self, focus: TsfFocus, fresh: bool) -> bool;
    /// Ends the compositions in the store's context, keeping their text
    /// (`ITfContextOwnerCompositionServices::TerminateComposition`).
    fn end_compositions(&self);
    /// Tells the store's sink the app's own changes.
    fn notify(&self, notices: Notices);
    /// Hands a key message to the keystroke manager, a press or a release: true when a text
    /// service ate it.
    fn key(&self, press: bool, wparam: usize, lparam: isize) -> bool;
    /// The window goes: its focus has no document manager, its input scope is the default one,
    /// and the context is gone. Before the window is destroyed.
    fn end(&self);
}

/// A window with no text services: what the tests' windows have, and any window when the
/// framework could not start.
pub(crate) struct NoTextServices;

impl TextServicesPort for NoTextServices {
    fn leave_field(&self) {}

    fn set_focus(&self, _focus: TsfFocus, _fresh: bool) -> bool {
        true
    }

    fn end_compositions(&self) {}

    fn notify(&self, _notices: Notices) {}

    fn key(&self, _press: bool, _wparam: usize, _lparam: isize) -> bool {
        false
    }

    fn end(&self) {}
}
