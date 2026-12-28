//! A field's autofill hint as the code for `UITextInputTraits.textContentType`.

use framebind_core::AutofillHint;

use crate::codes;

#[cfg(test)]
mod tests;

/// `CONTENT_NONE` for a field without a hint.
pub(crate) fn content_type(hint: Option<AutofillHint>) -> i32 {
    let Some(hint) = hint else {
        return codes::CONTENT_NONE;
    };
    match hint {
        AutofillHint::Username => codes::CONTENT_USERNAME,
        AutofillHint::Password => codes::CONTENT_PASSWORD,
        AutofillHint::NewPassword => codes::CONTENT_NEW_PASSWORD,
        AutofillHint::OneTimeCode => codes::CONTENT_ONE_TIME_CODE,
        AutofillHint::Email => codes::CONTENT_EMAIL,
        AutofillHint::Name => codes::CONTENT_NAME,
        AutofillHint::GivenName => codes::CONTENT_GIVEN_NAME,
        AutofillHint::FamilyName => codes::CONTENT_FAMILY_NAME,
        AutofillHint::Phone => codes::CONTENT_PHONE,
        AutofillHint::StreetAddress => codes::CONTENT_STREET_ADDRESS,
        AutofillHint::City => codes::CONTENT_CITY,
        AutofillHint::PostalCode => codes::CONTENT_POSTAL_CODE,
        AutofillHint::Country => codes::CONTENT_COUNTRY,
    }
}
