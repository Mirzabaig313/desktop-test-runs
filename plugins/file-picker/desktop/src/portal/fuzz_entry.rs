//! The entry for the `file_dialog_response` fuzz target in `fuzz/`: the reader of what the portal
//! says when its file dialog ended. The module exists only when cargo-fuzz builds with
//! `--cfg fuzzing`, so the stable build never sees it.

use framebind_portal::fuzz_entry::{INTERFACE, Input, MEMBER, PATH, SIGNAL};

use super::request::read_response;

/// Reads `bytes` as the body of a `Response`, in the form that the first byte chooses.
/// `fuzz/seed-bus-messages.sh` writes the seeds.
///
/// A path that is read is absolute, goes nowhere up, ends in a name and has no NUL, and its name as
/// text has no slash. A dialog that did not end well gives none.
pub fn file_dialog_response(bytes: &[u8]) {
    let Some(input) = Input::new(bytes, &["ua{sv}", "ua{ss}", "u", "(ua{sv})"]) else {
        return;
    };
    let fields = [
        (
            PATH,
            "/org/freedesktop/portal/desktop/request/1_5/framebind",
        ),
        (INTERFACE, "org.freedesktop.portal.Request"),
        (MEMBER, "Response"),
    ];
    let Some(message) = input.message(SIGNAL, &fields) else {
        return;
    };
    let Ok(Some(picked)) = read_response(&message) else {
        return;
    };
    assert_eq!(input.number_at(0), Some(0));
    let path = picked.as_bytes();
    assert!(path.starts_with(b"/") && !path.contains(&0));
    assert!(!path.split(|byte| *byte == b'/').any(|part| part == b".."));
    assert!(!picked.file_name().is_empty());
    assert!(!picked.display_name().contains('/'));
}
