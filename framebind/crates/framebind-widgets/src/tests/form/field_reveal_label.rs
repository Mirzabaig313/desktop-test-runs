//! `TextField::reveal_label`: the secret field's eye is named by the app's label in place of
//! "Show password", in both states; the default name stays "Show password"; a plain field gets
//! no eye from it.

use accesskit::{Role, Toggled, TreeUpdate};
use framebind_core::{App, EditBuffer, signal};

use super::{app_at, middle, tap};
use crate::tests::accessibility::{all, labelled, tree};
use crate::{secret_field, text_field};

const SCALE: f32 = 2.0;

/// An app over a secret field holding "123456", named "Code", built by `f` from it.
fn app_with(f: impl FnOnce(crate::TextField) -> crate::TextField + 'static) -> App {
    app_at(400, SCALE, move || {
        let mut b = EditBuffer::new_secret();
        b.insert("123456");
        f(secret_field(signal(b)).placeholder("Code"))
    })
}

/// The buttons that tell a toggle state: the eye, if there is one.
fn toggles(u: &TreeUpdate) -> Vec<(Option<String>, Option<Toggled>)> {
    all(u, Role::Button)
        .into_iter()
        .filter(|(_, n)| n.toggled().is_some())
        .map(|(_, n)| (n.label().map(str::to_owned), n.toggled()))
        .collect()
}

#[test]
fn the_eye_is_named_by_its_reveal_label() {
    let mut app = app_with(|f| f.reveal_label("Show code"));
    let u = tree(&mut app);
    assert_eq!(
        toggles(&u),
        [(Some("Show code".to_owned()), Some(Toggled::False))],
        "one eye, named by the app, masked"
    );
    let eye = labelled(&u, Role::Button, "Show code")
        .1
        .bounds()
        .expect("bounds");
    let (x, y) = middle(eye);
    // The tree's bounds are in dp; a pointer is in pixels.
    tap(&mut app, x * SCALE, y * SCALE);
    app.frame(16_000_000);
    let u = tree(&mut app);
    assert_eq!(
        toggles(&u),
        [(Some("Show code".to_owned()), Some(Toggled::True))],
        "the same name while the code shows; the toggle tells the state"
    );
    assert_eq!(
        [Role::TextInput, Role::PasswordInput]
            .into_iter()
            .flat_map(|r| all(&u, r))
            .find_map(|(_, n)| n.value()),
        Some("123456"),
        "the tap revealed it"
    );
}

#[test]
fn the_default_eye_is_still_show_password() {
    let mut app = app_with(|f| f);
    let u = tree(&mut app);
    assert_eq!(
        toggles(&u),
        [(Some("Show password".to_owned()), Some(Toggled::False))]
    );
}

#[test]
fn a_reveal_label_on_a_plain_field_adds_nothing() {
    let mut app = app_at(400, SCALE, || {
        text_field(signal(EditBuffer::new("123456")))
            .placeholder("Code")
            .reveal_label("Show code")
    });
    let u = tree(&mut app);
    assert_eq!(toggles(&u), [], "no eye");
    assert!(all(&u, Role::Button).is_empty(), "no button at all");
    assert!(
        u.nodes.iter().all(|(_, n)| n.label() != Some("Show code")),
        "the label is nowhere"
    );
}
