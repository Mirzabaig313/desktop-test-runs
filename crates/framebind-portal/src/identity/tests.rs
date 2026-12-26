//! What an app id is.

use super::{MAX_APP_ID_BYTES, is_app_id};

#[test]
fn an_id_is_one_that_desktops_take() {
    let longest = format!("a.{}", "b".repeat(MAX_APP_ID_BYTES - 2));
    for id in [
        "dev.framebind.gallery",
        "a.b",
        "org.a_b.C-9",
        "_a.-b",
        &longest,
    ] {
        assert!(is_app_id(id), "{id}");
    }
    let too_long = format!("{longest}b");
    for id in [
        "", ".", "app", "a.", ".a", "a..b", "a.9b", "9a.b", "a b.c", "a.b:c", "a/b.c", "é.b",
        "a.b\0", &too_long,
    ] {
        assert!(!is_app_id(id), "{id}");
    }
}
