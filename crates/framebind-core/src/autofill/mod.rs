//! Autofill into the app's own text fields: the hint a field gives the user's password manager
//! ([`AutofillHint`]), what a host tells the system about a hinted field ([`AutofillField`]),
//! and the field's name while the two talk ([`AutofillId`]). The list of the fields that can be
//! filled now and the fill itself are on the app (`app/autofill.rs`).
//!
//! A field without a hint is in no list and has no id, so no fill reaches it.

use std::fmt;
use std::hash::{BuildHasher, RandomState};
use std::num::NonZeroI32;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use framebind_text::EditBuffer;

use crate::element::ElementId;
use crate::reactive::{Memo, Signal, memo, signal};
use crate::text_input::{InputConfig, InputKind};
use crate::view::BuildCx;
// Named only by the doc links.
#[cfg(doc)]
use crate::App;

/// What a text field holds, for the user's password manager to fill it
/// ([`InputConfig::with_autofill`]).
///
/// Never hint a master password or a vault entry: a hint tells the autofill service the user
/// chose that the field is on the screen, and lets that service write into it.
///
/// Exhaustive on purpose, as the host-facing enums are (D-PROC-14): a host names each hint in
/// its platform's words, so it fails to compile until it handles a new one.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AutofillHint {
    /// The name the user signs in with. An email address used to sign in is this one, with
    /// [`InputKind::Email`].
    Username,
    /// The password of an account the user has.
    Password,
    /// A password the user makes now, for a new account or in place of the old one.
    NewPassword,
    /// A code sent to the user for one sign-in. One field takes the whole code.
    OneTimeCode,
    /// An email address that is not the sign-in name.
    Email,
    /// The user's full name.
    Name,
    /// The user's given (first) name.
    GivenName,
    /// The user's family (last) name.
    FamilyName,
    /// A phone number.
    Phone,
    /// A street address, in one line or several.
    StreetAddress,
    /// A city or town.
    City,
    /// A postal code.
    PostalCode,
    /// A country.
    Country,
}

impl AutofillHint {
    /// Whether a field of `kind` over a buffer that is, or is not, a secret one
    /// ([`EditBuffer::is_secret`]) may carry this hint. A hint that does not fit is ignored: the
    /// host is told of none.
    ///
    /// [`Password`](Self::Password) and [`NewPassword`](Self::NewPassword) fit only a field that
    /// [holds a secret](InputKind::holds_secret), so a filled password always lands in a buffer
    /// that wipes it. Such a field takes no other hint but [`OneTimeCode`](Self::OneTimeCode). A
    /// [multiline](InputKind::Multiline) field takes only [`StreetAddress`](Self::StreetAddress).
    #[must_use]
    pub fn fits(self, kind: InputKind, secret_buffer: bool) -> bool {
        let secret = kind.holds_secret(secret_buffer);
        let one_line = kind != InputKind::Multiline;
        match self {
            AutofillHint::Password | AutofillHint::NewPassword => secret,
            AutofillHint::OneTimeCode => secret || one_line,
            AutofillHint::StreetAddress => !secret,
            AutofillHint::Username
            | AutofillHint::Email
            | AutofillHint::Name
            | AutofillHint::GivenName
            | AutofillHint::FamilyName
            | AutofillHint::Phone
            | AutofillHint::City
            | AutofillHint::PostalCode
            | AutofillHint::Country => !secret && one_line,
        }
    }
}

/// Names one hinted field to the platform's autofill, from its first listing
/// ([`App::autofill_fields`]) until the field goes. A positive number that is given once in the
/// process and never again, so a fill that arrives late finds no other field. The numbers of a
/// process start at a random place, since a platform can bring a fill back for a process that has
/// died: its id names no field of the new process, except by chance. It is not the field's
/// accessibility id, which can change while the field lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AutofillId(NonZeroI32);

/// The numbers a process gives its fields, counted up from a random start.
struct Numbers {
    start: OnceLock<u64>,
    given: AtomicU64,
}

/// The start is below this, so at least half of the positive `i32`s are left to give.
const START_LIMIT: u64 = 1 << 30;

static NUMBERS: Numbers = Numbers::new();

impl Numbers {
    const fn new() -> Numbers {
        Numbers {
            start: OnceLock::new(),
            given: AtomicU64::new(0),
        }
    }

    /// The next number, or `None` once all of them are given. `draw` gives the start its random
    /// value, at the first number only. The counter is wider than the numbers, so it never comes
    /// round to one it gave.
    fn next(&self, draw: impl FnOnce() -> u64) -> Option<AutofillId> {
        let start = *self.start.get_or_init(|| draw() % START_LIMIT);
        let n = start + self.given.fetch_add(1, Ordering::Relaxed) + 1;
        i32::try_from(n).ok().and_then(AutofillId::new)
    }
}

/// A random number: std seeds each `RandomState` from the system's random source.
fn random() -> u64 {
    RandomState::new().hash_one(0_u8)
}

impl AutofillId {
    /// The id numbered `raw`, as a host read it back from its platform; `None` for a number that
    /// is not positive. A number no field has is still an id: a fill for it is refused.
    #[must_use]
    pub const fn new(raw: i32) -> Option<AutofillId> {
        match NonZeroI32::new(raw) {
            Some(n) if n.is_positive() => Some(AutofillId(n)),
            _ => None,
        }
    }

    /// Its number, above 0, for the host to carry.
    #[must_use]
    pub const fn get(self) -> i32 {
        self.0.get()
    }

    /// The process's next id, or `None` once all of them are given: the field is then not listed.
    pub(crate) fn next() -> Option<AutofillId> {
        NUMBERS.next(random)
    }
}

/// A hinted field that can be filled now ([`App::autofill_fields`]): all a host tells the
/// platform's autofill about it. It holds no text, no length and no placeholder.
///
/// Its `Debug` leaves the box out: a field laid out to the width of its text would show in it how
/// long the text is.
#[derive(Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct AutofillField {
    /// Names the field in a fill ([`App::autofill`]).
    pub id: AutofillId,
    /// What the field holds.
    pub hint: AutofillHint,
    /// The field's box in physical window px, `[x, y, width, height]`, as laid out last. A field
    /// scrolled out of view has a box outside the scroller's.
    ///
    /// A field that holds a secret gives the whole width of the window in place of its own, since
    /// a box laid out to its text would show the text's length.
    pub bounds: [f32; 4],
    /// What the keyboard is told about the field.
    pub config: InputConfig,
    /// Whether the field has the keyboard focus.
    pub focused: bool,
}

impl fmt::Debug for AutofillField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AutofillField")
            .field("id", &self.id)
            .field("hint", &self.hint)
            .field("config", &self.config)
            .field("focused", &self.focused)
            .finish_non_exhaustive()
    }
}

/// What autofill keeps for an element (`Tree::autofill`), made when the first of the two is needed.
#[derive(Default)]
pub(crate) struct AutofillSlot {
    /// The field's id, given at its first listing. A new text input on the element starts
    /// without one.
    pub id: Option<AutofillId>,
    /// The buffer's revision after the last fill, for [`BuildCx::autofilled`].
    pub filled: Option<Signal<Option<u64>>>,
}

impl BuildCx<'_> {
    /// Whether `e`'s [text input](BuildCx::text_input) over `buffer` still holds what a fill put
    /// there ([`App::autofill`]): true from the fill to the next change of the text, whoever makes
    /// it. A field draws a tint while it is true, so the user sees which fields were filled.
    ///
    /// It is made in `e`'s scope, so read it from there or from a scope below it. For a removed
    /// `e`, or one without a live scope, it is always false.
    pub fn autofilled(&mut self, e: ElementId, buffer: Signal<EditBuffer>) -> Memo<bool> {
        let mut made = None;
        self.in_scope_of(e, || {
            let filled = self.filled_signal(e);
            made = Some(memo(move || {
                filled
                    .get()
                    .is_some_and(|at| buffer.try_with(EditBuffer::revision) == Some(at))
            }));
        });
        made.unwrap_or_else(|| memo(|| false))
    }

    /// `e`'s [`AutofillSlot::filled`], made in the current scope on the first call.
    fn filled_signal(&self, e: ElementId) -> Signal<Option<u64>> {
        let existing = self.tree.borrow().autofill.get(&e).and_then(|s| s.filled);
        existing.unwrap_or_else(|| {
            let filled = signal(None);
            let mut tree = self.tree.borrow_mut();
            if tree.elements.contains(e) {
                tree.autofill.entry(e).or_default().filled = Some(filled);
            }
            filled
        })
    }
}

#[cfg(test)]
mod tests;
