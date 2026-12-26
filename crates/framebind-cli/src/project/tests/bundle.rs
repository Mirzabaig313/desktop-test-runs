//! The bundle identifier rule: Apple's characters, and the segment rules of the application id.

use crate::project::is_bundle_id;

#[test]
fn bundle_ids_hold_letters_digits_hyphens_and_dots() {
    for id in [
        "com.example.hello-app",
        "org.acme.App2",
        "a.b",
        "com.acme.my-app.beta-2",
    ] {
        assert!(is_bundle_id(id), "{id}");
    }
}

#[test]
fn a_bundle_id_refuses_what_apple_refuses() {
    for id in [
        "",
        "single",
        "com.example.hello_app",
        "com..x",
        ".com.x",
        "com.x.",
        "com.1x.y",
        "com.-x.y",
        "com.ex ample.y",
        "com.ex\u{e4}mple.y",
        "com.example.x;y",
    ] {
        assert!(!is_bundle_id(id), "{id:?}");
    }
}
