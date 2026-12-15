//! The builder setters of [`InputConfig`] and [`EditColors`]: each changes its own field and
//! keeps the others, and all of them work in a `const`.

use framebind_render::color::Rgba;

use crate::{Capitalize, EditColors, EnterAction, InputConfig, InputKind};

const BASE: InputConfig = InputConfig::new(
    InputKind::Text,
    EnterAction::Done,
    true,
    Capitalize::Sentences,
);

const EMAIL: InputConfig = BASE
    .with_kind(InputKind::Email)
    .with_action(EnterAction::Next)
    .with_suggestions(false)
    .with_capitalize(Capitalize::None);

#[test]
fn input_config_setters_change_one_field_each() {
    assert_eq!(BASE.with_kind(InputKind::Email).kind, InputKind::Email);
    assert_eq!(BASE.with_action(EnterAction::Go).action, EnterAction::Go);
    assert!(!BASE.with_suggestions(false).suggestions);
    assert_eq!(
        BASE.with_capitalize(Capitalize::Words).capitalize,
        Capitalize::Words
    );
    let only_kind = BASE.with_kind(InputKind::Email);
    assert_eq!(
        (
            only_kind.action,
            only_kind.suggestions,
            only_kind.capitalize
        ),
        (BASE.action, BASE.suggestions, BASE.capitalize),
        "the others are kept"
    );
    assert_eq!(
        EMAIL,
        InputConfig::new(InputKind::Email, EnterAction::Next, false, Capitalize::None)
    );
}

const RED: Rgba = Rgba(255, 0, 0, 255);
const GREEN: Rgba = Rgba(0, 255, 0, 255);
const BLUE: Rgba = Rgba(0, 0, 255, 255);
const INK: Rgba = Rgba(20, 20, 20, 255);

const COLORS: EditColors = EditColors::new(INK, INK, INK)
    .with_caret(RED)
    .with_selection(GREEN)
    .with_composing(BLUE);

#[test]
fn edit_colors_setters_change_one_field_each() {
    assert_eq!(COLORS, EditColors::new(RED, GREEN, BLUE));
    let only_caret = EditColors::new(INK, GREEN, BLUE).with_caret(RED);
    assert_eq!(only_caret, COLORS);
    let only_selection = EditColors::new(RED, INK, BLUE).with_selection(GREEN);
    assert_eq!(only_selection, COLORS);
    let only_composing = EditColors::new(RED, GREEN, INK).with_composing(BLUE);
    assert_eq!(only_composing, COLORS);
}
