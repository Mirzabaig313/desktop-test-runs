//! Autofill: [`TextField::autofill`] and the tint of a filled field.

use framebind_core::{AutofillHint, BuildCx, InputKind, Memo, Rgba, untrack};

use super::{Parts, TextField, read};
use crate::hover::blended;
use crate::theme::Colors;

/// The share of the accent in a filled field. Small, so the text keeps its contrast.
const TINT_STRENGTH: f32 = 0.14;

impl TextField {
    /// Tells the user's password manager what the field holds, so it can fill it.
    ///
    /// **Do not use it on a master password or a vault entry.** The autofill service that the user
    /// chose learns that the field is on the screen, with its kind and place, and may write into
    /// it. It never learns the text or its length. Without this call it learns nothing.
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
    /// A fill replaces the text and goes through [`accept`](TextField::accept),
    /// [`max_chars`](TextField::max_chars) and [`on_change`](TextField::on_change), as a paste
    /// does. It moves no focus and reveals no secret. The field is tinted until its text changes
    /// again.
    ///
    /// A hint that does not fit the field ([`AutofillHint::fits`]) is ignored, with a panic in a
    /// debug build. A [`secret_field`](crate::secret_field) takes
    /// [`Password`](AutofillHint::Password), [`NewPassword`](AutofillHint::NewPassword) and
    /// [`OneTimeCode`](AutofillHint::OneTimeCode). The password hints fit no other field. A
    /// [multiline](TextField::multiline) field takes [`StreetAddress`](AutofillHint::StreetAddress)
    /// only.
    pub fn autofill(mut self, hint: AutofillHint) -> Self {
        self.autofill = Some(hint);
        self
    }
}

/// Whether the text came from autofill. `None` for a field without a hint.
pub(super) fn filled_mark(
    cx: &mut BuildCx,
    p: Parts,
    hint: Option<AutofillHint>,
) -> Option<Memo<bool>> {
    hint.map(|_| cx.autofilled(p.field, p.buffer))
}

/// The fill `rest`, tinted while `filled` is true. Read it inside the box's visual binding.
pub(super) fn tinted(rest: Rgba, colors: &Colors, filled: Option<Memo<bool>>) -> Rgba {
    if !filled.is_some_and(|filled| filled.get()) {
        return rest;
    }
    blended(Some(rest), colors.primary, TINT_STRENGTH).unwrap_or(rest)
}

/// Panics in a debug build when `hint` does not fit the field.
pub(super) fn check_hint(p: Parts, kind: InputKind, hint: Option<AutofillHint>) {
    debug_assert!(
        hint.is_none_or(|hint| {
            let secret = untrack(|| read(p.buffer, |b| b.is_secret()));
            hint.fits(kind, secret)
        }),
        "a password hint goes on a secret_field only, which takes no other hint but OneTimeCode; \
         a multiline field takes StreetAddress only"
    );
}
