//! `TextField::autofill`: the hint reaches the app's list, a fill keeps the field's own rules, and
//! the tint shows until the next edit.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::testing;
use framebind_core::{
    AutofillField, AutofillHint, EditBuffer, ImeText, InputKind, MenuAction, PlatformRequest,
};
use framebind_render::color::to_linear_premul;

use super::{Harness, MS, glyphs_in, harness};
use crate::{
    TextField, contrast_ratio_linear, default_theme, search_field, secret_field, text_field,
};

/// The fields the app lists.
fn listed(h: &mut Harness) -> Vec<AutofillField> {
    let mut out = Vec::new();
    h.app.autofill_fields(&mut out);
    out
}

/// Fills the one listed field.
fn fill(h: &mut Harness, text: &str) -> bool {
    let fields = listed(h);
    let [field] = fields[..] else {
        panic!("{} fields listed", fields.len());
    };
    h.app.autofill(field.id, text)
}

/// The colour of the box: the first quad of a frame, which the box's own fill is.
fn box_fill(h: &mut Harness) -> [f32; 4] {
    h.app.repaint_all();
    h.now += 16;
    let frame = h.app.frame(h.now * MS).expect("a repaint draws");
    let quads = testing::instances(&frame.scene).quads;
    let boxed = quads.iter().find(|q| q.border_width > 0.0);
    boxed.expect("the box has a border").fill
}

fn password(buffer: framebind_core::Signal<EditBuffer>) -> TextField {
    secret_field(buffer).autofill(AutofillHint::Password)
}

#[test]
fn hinted_fields_are_listed() {
    let mut h = harness(400.0, EditBuffer::new_secret(), password);
    let fields = listed(&mut h);
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].hint, AutofillHint::Password);
    let mut h = harness(400.0, EditBuffer::new(""), |b| {
        text_field(b)
            .kind(InputKind::Email)
            .autofill(AutofillHint::Username)
    });
    let fields = listed(&mut h);
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].config.kind, InputKind::Email);
}

/// A field, a secret field and a search field with no hint give the system nothing, and their
/// keyboard config names none.
#[test]
fn unhinted_fields_are_not_listed() {
    let mut plain = harness(400.0, EditBuffer::new(""), text_field);
    let mut secret = harness(400.0, EditBuffer::new_secret(), secret_field);
    let mut search = harness(400.0, EditBuffer::new(""), search_field);
    for h in [&mut plain, &mut secret, &mut search] {
        assert_eq!(listed(h), []);
        h.tap(100.0, 24.0, 100);
        let requests = h.app.take_requests();
        let config = requests.iter().find_map(|r| match r {
            PlatformRequest::StartInput { config, .. } => Some(*config),
            _ => None,
        });
        assert_eq!(config.expect("the keyboard started").autofill, None);
        assert_eq!(listed(h), []);
    }
}

#[test]
fn disabled_and_read_only_fields_are_not_listed() {
    let mut h = harness(400.0, EditBuffer::new(""), |b| {
        password(b).read_only(|| true)
    });
    assert_eq!(listed(&mut h), []);
    let mut h = harness(400.0, EditBuffer::new(""), |b| {
        password(b).enabled(framebind_core::signal(false))
    });
    assert_eq!(listed(&mut h), []);
}

#[test]
fn a_filled_password_stays_masked() {
    let mut h = harness(400.0, EditBuffer::new_secret(), password);
    assert!(fill(&mut h, "hunter2"));
    assert_eq!(h.text(), "hunter2");
    h.now += 16;
    let frame = h.app.frame(h.now * MS).expect("the fill is drawn");
    let ink = default_theme(false).colors.on_surface;
    let bullets = glyphs_in(&testing::instances(&frame.scene).glyphs, ink);
    // Seven of one glyph, the bullet: the letters of the text have different heights.
    let height = bullets[0].bounds[3];
    assert!(bullets.iter().all(|g| g.bounds[3] == height));
    assert_eq!(bullets.len(), 7);
    h.tap(100.0, 24.0, 100);
    assert_eq!(
        h.app.ime_text(ImeText::Before(9)).as_deref(),
        Some("•••••••")
    );
}

#[test]
fn a_fill_runs_the_fields_options() {
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    let log = Rc::clone(&seen);
    let mut h = harness(400.0, EditBuffer::new_secret(), move |b| {
        secret_field(b)
            .autofill(AutofillHint::OneTimeCode)
            .accept(|c| c.is_ascii_digit())
            .max_chars(6)
            .on_change(move |t| log.borrow_mut().push(t.to_owned()))
    });
    assert!(fill(&mut h, "123 456 789"));
    assert_eq!(h.text(), "123456");
    assert_eq!(seen.borrow()[..], ["123456"]);
}

#[test]
fn a_filled_field_is_tinted_until_an_edit() {
    let mut h = harness(400.0, EditBuffer::new(""), |b| {
        text_field(b).autofill(AutofillHint::Username)
    });
    let surface = to_linear_premul(default_theme(false).colors.surface);
    assert_eq!(box_fill(&mut h), surface);
    // Its line break becomes a space, which is part of the fill.
    assert!(fill(&mut h, "ann\nbell"));
    assert_eq!(h.text(), "ann bell");
    assert_ne!(box_fill(&mut h), surface, "tinted");
    h.tap(100.0, 24.0, 100);
    assert_ne!(box_fill(&mut h), surface, "a tap is no edit");
    h.commit("e");
    assert_eq!(box_fill(&mut h), surface, "typed text is not filled");
}

/// The tint is light: body text on it keeps 4.5:1, light and dark.
#[test]
fn text_reads_on_the_tint() {
    for dark in [false, true] {
        let mut h = harness(400.0, EditBuffer::new(""), |b| {
            text_field(b).autofill(AutofillHint::Username)
        });
        h.app.set_system_dark(dark);
        let rest = box_fill(&mut h);
        assert!(fill(&mut h, "ann"));
        let tint = box_fill(&mut h);
        assert_ne!(tint, rest, "dark: {dark}");
        let ink = to_linear_premul(default_theme(dark).colors.on_surface);
        let ratio = contrast_ratio_linear(ink, tint);
        assert!(ratio >= 4.5, "{ratio} (dark: {dark})");
    }
}

/// A fill opens no way for the text to leave: Copy still copies nothing from a masked field.
#[test]
fn a_filled_password_does_not_copy() {
    let mut h = harness(400.0, EditBuffer::new_secret(), password);
    assert!(fill(&mut h, "hunter2"));
    h.tap(100.0, 24.0, 100);
    h.app.take_requests();
    h.app
        .ime_edit(framebind_core::ImeEdit::Menu(MenuAction::SelectAll));
    h.app
        .ime_edit(framebind_core::ImeEdit::Menu(MenuAction::Copy));
    let copied = |r: &PlatformRequest| matches!(r, PlatformRequest::Copy { .. });
    assert!(!h.app.take_requests().iter().any(copied));
}

#[cfg(debug_assertions)]
mod misplaced {
    use super::*;

    #[test]
    #[should_panic(expected = "a password hint goes on a secret_field only")]
    fn a_plain_field_refuses_a_password_hint() {
        harness(400.0, EditBuffer::new(""), |b| {
            text_field(b).autofill(AutofillHint::Password)
        });
    }

    #[test]
    #[should_panic(expected = "a password hint goes on a secret_field only")]
    fn a_secret_field_refuses_a_name_hint() {
        harness(400.0, EditBuffer::new_secret(), |b| {
            secret_field(b).autofill(AutofillHint::Username)
        });
    }

    #[test]
    #[should_panic(expected = "a multiline field takes StreetAddress only")]
    fn a_multiline_field_refuses_a_name_hint() {
        harness(400.0, EditBuffer::new(""), |b| {
            text_field(b)
                .autofill(AutofillHint::Name)
                .multiline(2, None)
        });
    }
}
