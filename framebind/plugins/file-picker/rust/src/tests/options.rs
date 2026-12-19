//! `PickOptions`: the types a pick offers, checked before anything is sent.

use framebind_core::plugin::CancelToken;

use super::{HANG_GUARD, answering, calls, closed_reply, pick_on_worker, picker_with};
use crate::{MAX_TYPE_BYTES, MAX_TYPES, PickError, PickOptions};

/// The types `with_types` keeps for `types`, or its error.
fn kept(types: &[&str]) -> Result<Vec<String>, PickError> {
    PickOptions::new()
        .with_types(types)
        .map(|options| options.types().to_vec())
}

#[test]
fn a_bad_type_is_refused_before_sending() {
    let at_limit = format!("application/{}", "a".repeat(MAX_TYPE_BYTES - 12));
    let past = format!("{at_limit}a");
    let refused = [
        past.as_str(),
        "",
        "image",
        "image//png",
        "image/",
        "/png",
        "Image/png",
        "image/PNG",
        "image/png ",
        " image/png",
        "text/plain;charset=utf-8",
        "*/png",
        "image/p*",
        "image/**",
        "**/*",
        "image/p\u{e9}g",
        "image/png\0",
        "image/pn\"g",
        "image/pn(g",
        "image/pn,g",
    ];
    for bad in refused {
        assert_eq!(kept(&[bad]), Err(PickError::BadType), "{bad:?}");
        // A bad type among good ones refuses the whole list.
        assert_eq!(
            kept(&["text/plain", bad]),
            Err(PickError::BadType),
            "{bad:?}"
        );
    }
    let nine = ["text/plain"; MAX_TYPES + 1];
    assert_eq!(kept(&nine), Err(PickError::BadType), "more than MAX_TYPES");
    // No pick can carry a refused type: the error comes from building the options, and a pick
    // with the options that were kept sends the good types only.
    let (_app, native, picker) = picker_with(answering(closed_reply()));
    assert_eq!(native.take(), []);
    let options = PickOptions::new()
        .with_types(&["text/plain"])
        .expect("valid");
    let options = options
        .with_types(&["Image/png"])
        .unwrap_or_else(|_| PickOptions::new());
    let result = pick_on_worker(&picker, options, &CancelToken::new())
        .recv_timeout(HANG_GUARD)
        .expect("the pick ends");
    assert!(matches!(result, Ok(None)));
    assert_eq!(
        calls(&native.take())[0].2,
        [1, 0, 0, 0, 0],
        "no type is sent"
    );
}

#[test]
fn good_types_are_kept_in_order() {
    let at_limit = format!("application/{}", "a".repeat(MAX_TYPE_BYTES - 12));
    let types = [
        "image/png",
        "image/*",
        "*/*",
        "application/vnd.oasis.opendocument.text",
        "text/x-c++src",
        "image/svg+xml",
        "application/x.a!b#c$d%e&f'g^h_i`j|k~l",
        at_limit.as_str(),
    ];
    assert_eq!(types.len(), MAX_TYPES);
    let expected: Vec<String> = types.iter().map(|t| (*t).to_owned()).collect();
    assert_eq!(kept(&types), Ok(expected));
}

#[test]
fn no_type_means_any_file() {
    assert_eq!(kept(&[]), Ok(Vec::new()));
    assert!(PickOptions::new().types().is_empty());
    assert!(PickOptions::default().types().is_empty());
}

#[test]
fn options_debug_prints_the_type_count() {
    let options = PickOptions::new()
        .with_types(&["image/png", "text/plain"])
        .expect("valid");
    assert_eq!(format!("{options:?}"), "PickOptions { types: 2 }");
}
