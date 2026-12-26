//! Every hint has a code of its own, and no hint has none.

use framebind_core::AutofillHint;

use super::content_type;
use crate::codes;

#[test]
fn each_hint_has_its_own_code() {
    let table = [
        (AutofillHint::Username, codes::CONTENT_USERNAME),
        (AutofillHint::Password, codes::CONTENT_PASSWORD),
        (AutofillHint::NewPassword, codes::CONTENT_NEW_PASSWORD),
        (AutofillHint::OneTimeCode, codes::CONTENT_ONE_TIME_CODE),
        (AutofillHint::Email, codes::CONTENT_EMAIL),
        (AutofillHint::Name, codes::CONTENT_NAME),
        (AutofillHint::GivenName, codes::CONTENT_GIVEN_NAME),
        (AutofillHint::FamilyName, codes::CONTENT_FAMILY_NAME),
        (AutofillHint::Phone, codes::CONTENT_PHONE),
        (AutofillHint::StreetAddress, codes::CONTENT_STREET_ADDRESS),
        (AutofillHint::City, codes::CONTENT_CITY),
        (AutofillHint::PostalCode, codes::CONTENT_POSTAL_CODE),
        (AutofillHint::Country, codes::CONTENT_COUNTRY),
    ];
    for (place, (hint, code)) in (1..).zip(table) {
        assert_eq!(content_type(Some(hint)), code, "{hint:?}");
        assert_eq!(code, place, "{hint:?}: the codes count up from 1");
    }
}

#[test]
fn a_field_without_a_hint_has_no_type() {
    assert_eq!(content_type(None), codes::CONTENT_NONE);
}
