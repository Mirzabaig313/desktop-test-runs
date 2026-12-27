//! A revealed secret's node in the accessibility tree: its text by default, the mask while the
//! host asks for revealed secrets masked (`App::mask_revealed_secrets`, the Windows host).

use framebind_text::EditBuffer;

use super::fields;
use crate::InputKind;

const SECRET: &str = "hunter2";

/// The roles of the tree's text inputs, and whether any node's value holds the secret.
fn tree_of(mask: bool) -> (Vec<accesskit::Role>, bool) {
    let mut buffer = EditBuffer::new_secret();
    buffer.insert(SECRET);
    let mut f = fields(buffer, InputKind::Secret { revealed: true });
    f.app.mask_revealed_secrets(mask);
    let tree = f.app.accessibility_tree();
    let roles = tree
        .nodes
        .iter()
        .map(|(_, n)| n.role())
        .filter(|r| {
            matches!(
                r,
                accesskit::Role::PasswordInput | accesskit::Role::TextInput
            )
        })
        .collect();
    let leaks = tree
        .nodes
        .iter()
        .any(|(_, n)| n.value().is_some_and(|v| v.contains(SECRET)));
    (roles, leaks)
}

#[test]
fn a_revealed_secret_is_its_text_by_default() {
    let (roles, leaks) = tree_of(false);
    assert!(roles.contains(&accesskit::Role::TextInput));
    assert!(leaks, "as Android reads a shown password");
}

#[test]
fn a_revealed_secret_is_the_mask_when_the_host_asks() {
    let (roles, leaks) = tree_of(true);
    assert!(roles.contains(&accesskit::Role::PasswordInput));
    assert!(!leaks, "no node holds the secret's text");
}
