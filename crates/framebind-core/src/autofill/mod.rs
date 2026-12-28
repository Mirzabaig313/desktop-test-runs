//! Autofill of the app's text fields by the user's password manager: the hint a field gives
//! ([`AutofillHint`]), what the host is told about it ([`AutofillField`]) and its name in a fill
//! ([`AutofillId`]). `app/autofill.rs` lists the fields and fills them. A field without a hint is
//! never listed or filled.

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
// For the doc links.
#[cfg(doc)]
use crate::App;

/// What a text field holds, for the user's password manager ([`InputConfig::with_autofill`]).
///
/// Never hint a master password or a vault entry. The autofill service learns that the field is on
/// the screen, and it may write into it.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AutofillHint {
    /// The name the user signs in with. Use it with [`InputKind::Email`] for an email address that
    /// is the sign-in name.
    Username,
    /// The password of an existing account.
    Password,
    /// A new password, for a new account or in place of the old one.
    NewPassword,
    /// A code sent to the user for one sign-in. One field takes the whole code.
    OneTimeCode,
    /// An email address that is not the sign-in name.
    Email,
    /// The user's full name.
    Name,
    /// The user's given name.
    GivenName,
    /// The user's family name.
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
    /// Whether a field of `kind` may carry this hint. `secret_buffer` is [`EditBuffer::is_secret`].
    /// A hint that does not fit is ignored.
    ///
    /// [`Password`](Self::Password) and [`NewPassword`](Self::NewPassword) fit only a field that
    /// [holds a secret](InputKind::holds_secret), so that a filled password is always wiped. Such a
    /// field takes no other hint but [`OneTimeCode`](Self::OneTimeCode). A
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

/// Names a hinted field to the platform's autofill, from its first listing
/// ([`App::autofill_fields`]) until the field goes. An id is used once per process, so a late fill
/// reaches no other field. The numbers start at a random place, because a platform can deliver a
/// fill for a process that has died. This is not the field's accessibility id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AutofillId(NonZeroI32);

/// Counts up from a random start.
struct Numbers {
    start: OnceLock<u64>,
    given: AtomicU64,
}

/// Leaves at least half of the positive `i32`s.
const START_LIMIT: u64 = 1 << 30;

static NUMBERS: Numbers = Numbers::new();

impl Numbers {
    const fn new() -> Numbers {
        Numbers {
            start: OnceLock::new(),
            given: AtomicU64::new(0),
        }
    }

    /// The next id, or `None` when they are used up. `draw` gives the random start, on the first
    /// call only. The counter is wider than an id, so it never repeats one.
    fn next(&self, draw: impl FnOnce() -> u64) -> Option<AutofillId> {
        let start = *self.start.get_or_init(|| draw() % START_LIMIT);
        let n = start + self.given.fetch_add(1, Ordering::Relaxed) + 1;
        i32::try_from(n).ok().and_then(AutofillId::new)
    }
}

/// Std seeds each `RandomState` from the system's random source.
fn random() -> u64 {
    RandomState::new().hash_one(0_u8)
}

impl AutofillId {
    /// The id with the number `raw`, as the platform handed it back. `None` unless it is positive.
    #[must_use]
    pub const fn new(raw: i32) -> Option<AutofillId> {
        match NonZeroI32::new(raw) {
            Some(n) if n.is_positive() => Some(AutofillId(n)),
            _ => None,
        }
    }

    /// The number, always positive.
    #[must_use]
    pub const fn get(self) -> i32 {
        self.0.get()
    }

    /// The process's next id, or `None` when they are used up.
    pub(crate) fn next() -> Option<AutofillId> {
        NUMBERS.next(random)
    }
}

/// What a host tells the platform's autofill about a field ([`App::autofill_fields`]). It holds
/// neither the text nor its length.
///
/// `Debug` leaves out the box, whose width can show the length of the text.
#[derive(Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct AutofillField {
    /// Names the field in a fill ([`App::autofill`]).
    pub id: AutofillId,
    /// What the field holds.
    pub hint: AutofillHint,
    /// The field's box in physical window px, `[x, y, width, height]`, from the last layout. A
    /// field that holds a secret reports the width of the window, because its own can show the
    /// length of the text.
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

#[derive(Default)]
pub(crate) struct AutofillSlot {
    /// Given at the first listing. A new text input on the element gets a new one.
    pub id: Option<AutofillId>,
    /// The buffer's revision after the last fill.
    pub filled: Option<Signal<Option<u64>>>,
}

impl BuildCx<'_> {
    /// Whether `e`'s [text input](BuildCx::text_input) over `buffer` still holds what a fill put
    /// there ([`App::autofill`]). It turns false at the next change of the text. A field can show a
    /// tint while it is true.
    ///
    /// The memo belongs to `e`'s scope. It is always false for an `e` that is removed or has no
    /// live scope.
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

    /// [`AutofillSlot::filled`], made in the current scope on the first call.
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
