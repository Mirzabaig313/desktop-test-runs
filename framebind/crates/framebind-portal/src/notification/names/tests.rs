//! How the app is named, and which desktop is Plasma.

use super::{MAX_NAME_BYTES, app_name, is_plasma, program_name};

#[test]
fn plasma_is_known_by_its_name() {
    for (desktop, is_so) in [
        ("KDE", true),
        ("ubuntu:kde", true),
        ("GNOME", false),
        ("KDEish:XFCE", false),
        ("", false),
    ] {
        assert_eq!(is_plasma(desktop), is_so, "{desktop}");
    }
}

#[test]
fn a_name_is_safe_and_the_apps_own() {
    let long = "é".repeat(200);
    for (app_id, program, name) in [
        (Some("org.example.App"), "app", "org.example.App"),
        (None, "app-1.2_x", "app-1.2_x"),
        (None, "my app:é", "my_app__"),
        (None, "app (deleted)", "app"),
        (None, &long, &"_".repeat(MAX_NAME_BYTES)),
        (None, "", ""),
    ] {
        assert_eq!(app_name(app_id, program), name, "{program}");
    }
    assert!(!program_name().is_empty(), "the test's program has a name");
}
