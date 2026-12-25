//! A password in the elements (D-SEC-23): bullets and a secure field while it is masked, with the
//! typed text in no property of any element and in no notification; its text once it is shown.

use objc2_foundation::NSString;

use crate::checks::Check;
use crate::notices;
use crate::rig::{Element, Rig, take_hooks, take_lines};

pub const ALL: &[Check] = &[
    (
        "a_masked_field_is_secure_bullets",
        a_masked_field_is_secure_bullets,
    ),
    ("a_shown_field_is_read_out", a_shown_field_is_read_out),
    (
        "a_hidden_window_answers_the_masked_tree",
        a_hidden_window_answers_the_masked_tree,
    ),
    (
        "no_string_property_holds_the_marker",
        no_string_property_holds_the_marker,
    ),
];

const MARKER: &str = "Fb8-secret-marker-pass-QzW!#7";

/// The Fields page with the marker typed into the password.
fn typed() -> Rig {
    let mut rig = Rig::asked();
    rig.open("Fields");
    rig.the("AXTextField", "Password").focus(true);
    rig.settle();
    rig.type_text(MARKER);
    rig
}

fn bullets() -> String {
    "\u{2022}".repeat(MARKER.len())
}

fn a_masked_field_is_secure_bullets() {
    let rig = typed();
    let field = rig.the("AXTextField", "Password");
    assert_eq!(field.subrole().as_deref(), Some("AXSecureTextField"));
    assert_eq!(field.text(), Some(bullets()));
    assert_eq!(
        usize::try_from(field.characters()).ok(),
        Some(MARKER.len()),
        "the length of the bullets it gives"
    );
    assert!(field.is_focused());
    take_hooks();
    field.write("written by another program");
    rig.the("AXCheckBox", "Show password").write("1");
    assert_eq!(take_hooks(), 0, "a written value asks the app nothing");
    assert_eq!(field.text(), Some(bullets()), "and is not kept");
}

fn a_shown_field_is_read_out() {
    let mut rig = typed();
    rig.press("AXCheckBox", "Show password");
    let field = rig.the("AXTextField", "Password");
    assert_eq!(field.subrole(), None);
    assert_eq!(field.text().as_deref(), Some(MARKER));
    assert_eq!(usize::try_from(field.characters()).ok(), Some(MARKER.len()));
    rig.press("AXCheckBox", "Show password");
    let field = rig.the("AXTextField", "Password");
    assert_eq!(field.subrole().as_deref(), Some("AXSecureTextField"));
    assert_eq!(field.text(), Some(bullets()));
}

/// A shown password whose window is hidden is masked in the tree a program asks for then.
fn a_hidden_window_answers_the_masked_tree() {
    let mut rig = typed();
    rig.press("AXCheckBox", "Show password");
    rig.foreground(false);
    let field = rig.the("AXTextField", "Password");
    assert_eq!(field.subrole().as_deref(), Some("AXSecureTextField"));
    assert_ne!(field.text().as_deref(), Some(MARKER));
    assert!(
        rig.walk()
            .iter()
            .all(|(_, e)| texts(e).iter().all(|t| !t.contains(MARKER)))
    );
}

/// Every text an element answers, the superclass's own properties among them.
fn texts(element: &Element) -> Vec<String> {
    let strings = [
        element.raw_role(),
        element.raw_subrole(),
        element.raw_role_description(),
        element.raw_label(),
        element.raw_help(),
        element.raw_value_description(),
        element.raw_title(),
        element.raw_placeholder(),
        element.raw_identifier(),
        element.raw_selected_text(),
        element
            .raw_value()
            .and_then(|v| v.downcast::<NSString>().ok()),
    ];
    let mut texts: Vec<String> = strings.iter().flatten().map(|s| s.to_string()).collect();
    texts.extend(element.actions());
    texts.extend(element.page_scrolls());
    // SAFETY: `description` of a live object.
    let described: objc2::rc::Retained<NSString> =
        unsafe { objc2::msg_send![&*element.0, description] };
    texts.push(described.to_string());
    texts
}

fn no_string_property_holds_the_marker() {
    let mut rig = Rig::asked();
    rig.open("Fields");
    rig.the("AXTextField", "Password").focus(true);
    rig.settle();
    notices::take();
    take_lines();
    rig.type_text(MARKER);
    // Any run of the marker, so a property that holds a part of it is found too.
    let parts: Vec<&str> = (0..=MARKER.len() - 6).map(|i| &MARKER[i..i + 6]).collect();
    let holds = |text: &str| parts.iter().any(|part| text.contains(part));
    assert!(holds(MARKER), "the search finds it where it is");
    let mut asked = 0;
    for (_, element) in rig.walk() {
        for text in texts(&element) {
            asked += 1;
            assert!(!holds(&text), "a property of an {}", element.role());
        }
    }
    assert!(asked > 50, "{asked} texts were read");
    let told = notices::take();
    assert!(!told.is_empty(), "the typing is told");
    assert!(told.iter().all(|n| !holds(&format!("{n:?}"))), "a notice");
    assert!(take_lines().iter().all(|line| !holds(line)), "the log");
}
