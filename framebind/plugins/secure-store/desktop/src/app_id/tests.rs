//! The rule of the app id.

use super::{AppId, AppIdError};

#[test]
fn a_bad_app_id_is_refused() {
    let long = format!("org.{}", "a".repeat(244));
    let bad = [
        "",
        ".",
        "app",
        "org.",
        ".app",
        "org..app",
        "org.1app",
        "org.my-app",
        "org.my app",
        "org.app/other",
        "org.app:name",
        "org.\u{e4}pp",
        "org.app\n",
        "org\\app.x",
        &long,
    ];
    for id in bad {
        let refused = AppId::new(id).err();
        assert_eq!(refused, Some(AppIdError::Invalid), "{id:?}");
    }
}

#[test]
fn an_id_at_the_bound_is_taken() {
    let id = format!("org.{}", "a".repeat(243));
    assert_eq!(id.len(), 247);
    assert!(AppId::new(&id).is_ok_and(|taken| taken.as_str() == id));
}

#[test]
fn an_id_is_kept_in_lower_case() {
    let taken = AppId::new("Org.Example.My_App2").ok();
    assert_eq!(
        taken.as_ref().map(AppId::as_str),
        Some("org.example.my_app2")
    );
}
