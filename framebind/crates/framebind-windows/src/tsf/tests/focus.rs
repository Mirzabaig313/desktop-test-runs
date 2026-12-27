//! Where the app's requests point the text services: a field the store's document manager with
//! its scope, a secret the empty one, and a new field a fresh context.

use framebind_core::InputKind;

use super::super::TsfFocus;
use super::{config, typist};

const SECRET: InputKind = InputKind::Secret { revealed: false };

#[test]
fn each_kind_has_its_input_scope() {
    let scope = |kind| TsfFocus::of(&config(kind)).input_scope();
    assert_eq!(scope(InputKind::Text), 0, "IS_DEFAULT");
    assert_eq!(scope(InputKind::Multiline), 0);
    assert_eq!(scope(InputKind::Url), 1, "IS_URL");
    assert_eq!(scope(InputKind::Email), 5, "IS_EMAIL_SMTPEMAILADDRESS");
    assert_eq!(scope(InputKind::Number), 29, "IS_NUMBER");
    assert_eq!(TsfFocus::of(&config(SECRET)), TsfFocus::Secret);
    assert_eq!(TsfFocus::Secret.input_scope(), 31, "IS_PASSWORD");
    assert_eq!(TsfFocus::Nothing.input_scope(), 0);
}

#[test]
fn a_field_takes_the_stores_manager_fresh() {
    let mut typist = typist(config(InputKind::Email), "a@b");
    assert_eq!(typist.focus_work(), None, "no field yet");
    typist.focus_first();
    assert_eq!(
        typist.focus_work(),
        Some((TsfFocus::Field { scope: 5 }, true))
    );
    assert_eq!(typist.focus_work(), None, "told once");
}

#[test]
fn a_secret_field_takes_the_empty_manager() {
    let mut typist = typist(config(SECRET), "hunter2");
    typist.focus_first();
    assert_eq!(typist.focus_work(), Some((TsfFocus::Secret, true)));
}

#[test]
fn a_secret_buffer_is_a_secret_whatever_its_config() {
    let mut typist = typist(config(SECRET), "hunter2");
    // The config says text, the buffer is a secret one: the keyboard is told a secret.
    typist.set_first_config(config(InputKind::Text));
    typist.focus_first();
    assert_eq!(typist.focus_work(), Some((TsfFocus::Secret, true)));
}

#[test]
fn leaving_a_secret_restores_the_stores_manager() {
    let mut typist = typist(config(SECRET), "hunter2");
    typist.focus_first();
    let _ = typist.work();
    typist.focus_second();
    assert_eq!(
        typist.focus_work(),
        Some((TsfFocus::Field { scope: 0 }, true))
    );
}

#[test]
fn another_field_starts_the_context_again() {
    let mut typist = typist(config(InputKind::Text), "abc");
    typist.focus_first();
    let _ = typist.work();
    typist.focus_second();
    assert_eq!(
        typist.focus_work(),
        Some((TsfFocus::Field { scope: 0 }, true)),
        "the same scope, a new field"
    );
}

#[test]
fn a_new_kind_on_the_same_field_sets_the_scope() {
    let mut typist = typist(config(InputKind::Text), "abc");
    typist.focus_first();
    let _ = typist.work();
    typist.set_first_config(config(InputKind::Url));
    assert_eq!(
        typist.focus_work(),
        Some((TsfFocus::Field { scope: 1 }, false))
    );
}

#[test]
fn a_field_that_becomes_a_secret_leaves_the_store() {
    let mut typist = typist(config(InputKind::Text), "abc");
    typist.focus_first();
    let _ = typist.work();
    typist.set_first_config(config(SECRET));
    assert_eq!(typist.focus_work(), Some((TsfFocus::Secret, true)));
}

#[test]
fn leaving_the_fields_leaves_both_managers() {
    let mut typist = typist(config(InputKind::Text), "abc");
    typist.focus_first();
    let _ = typist.work();
    typist.blur();
    assert_eq!(typist.focus_work(), Some((TsfFocus::Nothing, true)));
}

#[test]
fn a_focus_owed_twice_stays_fresh() {
    let mut typist = typist(config(InputKind::Text), "abc");
    typist.focus_first();
    // Not taken: the kind changes before the window hears of the new field.
    typist.set_first_config(config(InputKind::Number));
    assert_eq!(
        typist.focus_work(),
        Some((TsfFocus::Field { scope: 29 }, true))
    );
}
