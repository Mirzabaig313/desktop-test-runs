//! The rule of the Edit items alone: what each kind of field answers. The export's tests are in
//! `ffi/tests/menu.rs`.

use framebind_core::{Capitalize, EnterAction, ImeSelection, InputConfig, InputKind};

use super::field_items;
use crate::codes::{
    MENU_COPY, MENU_CUT, MENU_ENABLED_COPY, MENU_ENABLED_CUT, MENU_ENABLED_PASTE,
    MENU_ENABLED_SELECT_ALL, MENU_PASTE, MENU_SELECT_ALL,
};

const ALL: u32 =
    MENU_ENABLED_CUT | MENU_ENABLED_COPY | MENU_ENABLED_PASTE | MENU_ENABLED_SELECT_ALL;

fn config(kind: InputKind) -> InputConfig {
    InputConfig::new(kind, EnterAction::Done, true, Capitalize::None)
}

fn selection(start: usize, end: usize) -> ImeSelection {
    ImeSelection {
        start,
        end,
        composing: None,
    }
}

/// The items of a field of five units with two of them selected, on a Mac.
fn items(config: InputConfig) -> u32 {
    field_items(&config, &selection(1, 3), 5, false)
}

#[test]
fn a_selection_enables_every_item() {
    assert_eq!(items(config(InputKind::Text)), ALL);
    assert_eq!(items(config(InputKind::Multiline)), ALL);
}

#[test]
fn a_caret_leaves_cut_and_copy_off() {
    let items = field_items(&config(InputKind::Text), &selection(2, 2), 5, false);
    assert_eq!(items, MENU_ENABLED_PASTE | MENU_ENABLED_SELECT_ALL);
}

#[test]
fn an_empty_field_only_pastes() {
    let items = field_items(&config(InputKind::Text), &selection(0, 0), 0, false);
    assert_eq!(items, MENU_ENABLED_PASTE);
}

#[test]
fn a_secret_never_cuts_or_copies_on_a_mac() {
    for revealed in [false, true] {
        assert_eq!(
            items(config(InputKind::Secret { revealed })),
            MENU_ENABLED_PASTE | MENU_ENABLED_SELECT_ALL,
            "revealed {revealed}"
        );
    }
}

#[test]
fn a_secret_copies_revealed_where_copies_are_taken() {
    // The iPhone's rule: a shown secret's copy reaches its pasteboard, marked and cleared.
    for (revealed, copy) in [(false, 0), (true, MENU_ENABLED_COPY)] {
        let config = config(InputKind::Secret { revealed });
        assert_eq!(
            field_items(&config, &selection(1, 3), 5, true),
            copy | MENU_ENABLED_PASTE | MENU_ENABLED_SELECT_ALL,
            "revealed {revealed}"
        );
    }
}

#[test]
fn a_read_only_field_copies_and_selects() {
    assert_eq!(
        items(config(InputKind::Text).with_read_only(true)),
        MENU_ENABLED_COPY | MENU_ENABLED_SELECT_ALL
    );
}

#[test]
fn a_field_without_copy_pastes_and_selects() {
    assert_eq!(
        items(config(InputKind::Text).with_copy_allowed(false)),
        MENU_ENABLED_PASTE | MENU_ENABLED_SELECT_ALL
    );
}

#[test]
fn a_composition_turns_every_item_off() {
    // The input method owns the keys then, and a menu's edit would leave it a stale text.
    let composing = ImeSelection {
        composing: Some((1, 3)),
        ..selection(1, 3)
    };
    assert_eq!(
        field_items(&config(InputKind::Text), &composing, 5, false),
        0
    );
}

#[test]
fn each_edit_bit_is_its_menu_code() {
    for (bit, code) in [
        (MENU_ENABLED_CUT, MENU_CUT),
        (MENU_ENABLED_COPY, MENU_COPY),
        (MENU_ENABLED_PASTE, MENU_PASTE),
        (MENU_ENABLED_SELECT_ALL, MENU_SELECT_ALL),
    ] {
        assert_eq!(bit, 1 << code);
    }
}
