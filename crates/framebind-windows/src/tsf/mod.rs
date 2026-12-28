//! Text input through the Text Services Framework (TSF).
//!
//! Text services read and edit the focused field through the window's text store, a COM object that
//! holds no text ([`methods`], [`store`]). TSF can call the store from inside any call the host
//! makes into it, and the store needs the app. So the host calls TSF only while its client does not
//! run: the app's requests become [`TextWork`], which the window carries out later through
//! [`TextServicesPort`].
//!
//! **Secure entry.** For a secret field ([`InputKind::holds_secret`]) the window's focus moves to a
//! second document manager, whose context has no text store and is marked as closed to the
//! keyboard, and no key is offered to a text service. If one calls the store anyway, it finds an
//! empty text it cannot change.
//!
//! Input methods of the older kind (IMM32) get keys through the window's input context, with TSF or
//! without it. The window has none while a secret field has the keyboard's focus
//! ([`WindowCalls::attach_input_method`]). The keyboard layout stays, with its dead keys.
//!
//! A field that gets the focus gets a new context, so a text service cannot reach it through the
//! context of the field before.

use framebind_core::{InputConfig, InputKind};

use crate::tsf_map::lock::Notices;
#[cfg(doc)]
use crate::window::state::WindowCalls;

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

/// What a method answers after a panic.
pub(crate) const E_FAIL: i32 = 0x8000_4005_u32.cast_signed();

pub(crate) const STORE_ENTRY: &str = "tsf_store";

/// The text services then ask again where the field is.
pub(crate) const WM_MOVE: u32 = 0x0003;

/// `InputScope` in `inputscope.h`.
const IS_DEFAULT: i32 = 0;
const IS_URL: i32 = 1;
const IS_EMAIL_SMTPEMAILADDRESS: i32 = 5;
const IS_NUMBER: i32 = 29;
const IS_PASSWORD: i32 = 31;

/// What the text services are pointed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TsfFocus {
    /// No field: no document manager, and no key for a text service.
    Nothing,
    /// The store's document manager.
    Field {
        /// An `InputScope`.
        scope: i32,
    },
    /// The empty document manager and the password scope.
    Secret,
}

impl TsfFocus {
    /// `config` comes from `PlatformRequest::StartInput`, which already marks a field with a secret
    /// buffer as a secret.
    pub(crate) fn of(config: &InputConfig) -> TsfFocus {
        if config.kind.holds_secret(false) {
            return TsfFocus::Secret;
        }
        TsfFocus::Field {
            scope: input_scope(config.kind),
        }
    }

    pub(crate) fn input_scope(self) -> i32 {
        match self {
            TsfFocus::Nothing => IS_DEFAULT,
            TsfFocus::Field { scope } => scope,
            TsfFocus::Secret => IS_PASSWORD,
        }
    }

    pub(crate) fn is_field(self) -> bool {
        matches!(self, TsfFocus::Field { .. })
    }

    pub(crate) fn changes_manager(self, other: TsfFocus) -> bool {
        std::mem::discriminant(&self) != std::mem::discriminant(&other)
    }
}

fn input_scope(kind: InputKind) -> i32 {
    match kind {
        InputKind::Text | InputKind::Multiline => IS_DEFAULT,
        InputKind::Email => IS_EMAIL_SMTPEMAILADDRESS,
        InputKind::Url => IS_URL,
        InputKind::Number => IS_NUMBER,
        InputKind::Secret { .. } => IS_PASSWORD,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FocusChange {
    pub(crate) focus: TsfFocus,
    /// The store needs a new context: another field has the focus, or another document manager is
    /// needed.
    pub(crate) fresh: bool,
}

/// What the window tells the text services once the client has returned, in this order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TextWork {
    pub(crate) focus: Option<FocusChange>,
    /// The app ended its composition, so the text services' ends too and keeps its text.
    pub(crate) end_compositions: bool,
    /// The app's own changes.
    pub(crate) notices: Option<Notices>,
}

impl TextWork {
    pub(crate) fn is_empty(&self) -> bool {
        *self == TextWork::default()
    }
}

/// The window's calls into TSF. Each one can call the store back before it returns, so none is made
/// while the client runs.
pub(crate) trait TextServicesPort {
    /// Removes the store's context. The store serves no field meanwhile, so a call that comes
    /// through the old context does not reach the new one.
    fn leave_field(&self);
    /// Points the window's focus at `focus` and sets its input scope. `fresh` makes a new context
    /// first. False when TSF refused a step.
    fn set_focus(&self, focus: TsfFocus, fresh: bool) -> bool;
    /// Ends the compositions and keeps their text.
    fn end_compositions(&self);
    fn notify(&self, notices: Notices);
    /// Offers a key to the text services. True when one took it.
    fn key(&self, press: bool, wparam: usize, lparam: isize) -> bool;
    /// Releases everything the window has in TSF. Called before it is destroyed.
    fn end(&self);
}

/// For tests, and for a window whose TSF did not start.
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
