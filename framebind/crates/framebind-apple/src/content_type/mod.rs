//! The content type a field's autofill hint asks for (`UITextInputTraits.textContentType`), as the
//! code `framebind_host_content_type` answers. It builds for the tests of every target, so the
//! table is checked with no Mac.

use framebind_core::AutofillHint;

use crate::codes;

#[cfg(test)]
mod tests;

/// The `CONTENT_*` code of `hint`; `CONTENT_NONE` for a field that gave none. `hint` is the one
/// the app's core hands to hosts, which holds none that does not fit its field.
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
