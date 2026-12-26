//! Autofill into a field ([`TextField::autofill`]): the hint it gives the user's password manager,
//! and the tint a filled field shows until its next edit.

use framebind_core::{AutofillHint, BuildCx, Memo, Rgba};

use super::{Parts, TextField, read};
use crate::hover::blended;
use crate::theme::Colors;

/// How much of the accent a filled field's fill takes: enough to tell it from an unfilled one, and
/// little enough that the text on it keeps its contrast.
const TINT_STRENGTH: f32 = 0.14;

impl TextField {
    /// Never on a master password or a vault entry: the hint tells the autofill service the user
    /// chose that this field is on the screen, and lets it write into the field.
    ///
    /// Says what the field holds, so the user's password manager can fill it. Without this call
    /// the system is told nothing about the field. With it, the service learns the field's kind
    /// and place while it can be filled, never its text or its length. A sign-in form is two
    /// hinted fields:
    ///
    /// ```
    /// # use framebind_core::{AutofillHint, EditBuffer, InputKind, Signal};
    /// # use framebind_widgets::{TextField, secret_field, text_field};
    /// # fn fields(user: Signal<EditBuffer>, password: Signal<EditBuffer>) -> (TextField, TextField) {
    /// let user = text_field(user)
    ///     .placeholder("Email")
    ///     .kind(InputKind::Email)
    ///     .autofill(AutofillHint::Username);
    /// let password = secret_field(password)
    ///     .placeholder("Password")
    ///     .autofill(AutofillHint::Password);
    /// # (user, password)
    /// # }
    /// ```
    ///
    /// The text of a fill goes through [`accept`](TextField::accept) and
    /// [`max_chars`](TextField::max_chars) and calls [`on_change`](TextField::on_change), as a
    /// paste does. It replaces what the field held, moves no focus, presses no Enter and reveals
    /// no secret. The field shows a light tint of the accent until its text changes again.
    ///
    /// A [`secret_field`](crate::secret_field) takes [`Password`](AutofillHint::Password),
    /// [`NewPassword`](AutofillHint::NewPassword) and [`OneTimeCode`](AutofillHint::OneTimeCode)
    /// only, and the two password hints go on no other field; a
    /// [multiline](TextField::multiline) field takes
    /// [`StreetAddress`](AutofillHint::StreetAddress) only ([`AutofillHint::fits`]). Any other
    /// hint is ignored, and a debug build stops when the field is built.
    pub fn autofill(mut self, hint: AutofillHint) -> Self {
        self.autofill = Some(hint);
        self
    }
}

/// Whether the field shows what a fill put there; `None` for a field with no hint, which no fill
/// reaches.
pub(super) fn filled_mark(
    cx: &mut BuildCx,
    p: Parts,
    hint: Option<AutofillHint>,
) -> Option<Memo<bool>> {
    hint.map(|_| cx.autofilled(p.field, p.buffer))
}

/// A field's fill `rest`, tinted while `filled` says so. Read inside the box's visual binding.
pub(super) fn tinted(rest: Rgba, colors: &Colors, filled: Option<Memo<bool>>) -> Rgba {
    if !filled.is_some_and(|filled| filled.get()) {
        return rest;
    }
    blended(Some(rest), colors.primary, TINT_STRENGTH).unwrap_or(rest)
}

/// Stops a debug build when `hint` does not fit the field: the core ignores it.
pub(super) fn check_hint(p: Parts, kind: framebind_core::InputKind, hint: Option<AutofillHint>) {
    debug_assert!(
        hint.is_none_or(|hint| {
            let secret = framebind_core::untrack(|| read(p.buffer, |b| b.is_secret()));
            hint.fits(kind, secret)
        }),
        "a password hint goes on a secret_field only, which takes no other hint but OneTimeCode; \
         a multiline field takes StreetAddress only"
    );
}
