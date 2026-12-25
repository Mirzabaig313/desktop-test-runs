//! `framebind_host_key`: the hardware keyboard through the export, on the gallery.

use super::*;
use crate::codes::{
    KEY_BACKSPACE, KEY_CHARACTER, KEY_CONTEXT_MENU, KEY_DELETE, KEY_DOWN, KEY_ENTER, KEY_ESCAPE,
    KEY_FRAME, KEY_HANDLED, KEY_LEFT, KEY_RIGHT, KEY_TAB, KEY_UP, MOD_COMMAND, MOD_CONTROL,
    MOD_OPTION, MOD_SHIFT,
};
use framebind_core::{ImeEdit, Key, KeyEvent, Modifiers};

/// The answer for a key the app took: handled, and a frame wanted.
const TAKEN: i32 = KEY_HANDLED | KEY_FRAME;

/// A hardware press of a key with no character, not a repeat.
fn key(host: i64, code: i32, modifiers: i32) -> i32 {
    framebind_host_key(host, code, 0, modifiers, false, false)
}

/// A hardware press of a character key.
fn character(host: i64, c: char, modifiers: i32) -> i32 {
    framebind_host_key(host, KEY_CHARACTER, u32::from(c), modifiers, false, false)
}

fn edit(host: i64, edit: ImeEdit) {
    host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .ime_edit(edit);
}

/// The Home page's counter: the first label made of digits only.
fn counter(host: i64) -> String {
    let tree = host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .accessibility_tree();
    tree.nodes
        .iter()
        .filter(|(_, node)| node.label().is_none())
        .filter_map(|(_, node)| node.value())
        .find(|value| value.chars().all(|c| c.is_ascii_digit()))
        .expect("the counter shows")
        .to_owned()
}

/// Takes the platform requests the host queued through the core, so the queue's room does not
/// change the counts. Not `input.rs`'s `drain`, which takes them through the export and so also
/// records the traits the host remembers.
fn drain_requests(host: i64) {
    let mut held = host_of(host).expect("a live host");
    while held.core_mut().next_request().is_some() {}
}

/// Presses Tab until the focus is on `label`, at most 40 times.
fn tab_to(host: i64, clock: &mut Clock, label: &str) {
    for _ in 0..40 {
        if focused_label(host).as_deref() == Some(label) {
            return;
        }
        assert_eq!(key(host, KEY_TAB, 0), TAKEN);
        settle(host, clock);
    }
    panic!("Tab reaches {label}");
}

#[test]
fn tab_moves_the_focus() {
    let (host, mut clock) = home_host();
    assert_eq!(focused_label(host), None, "nothing is focused");
    assert_eq!(key(host, KEY_TAB, 0), TAKEN, "handled, and a frame");
    assert!(frame_due(host), "the host owes the frame it asked for");
    settle(host, &mut clock);
    assert!(focused_label(host).is_some(), "the first element has it");
    framebind_host_destroy(host);
}

#[test]
fn space_clicks_the_focused_button() {
    let (host, mut clock) = home_host();
    tab_to(host, &mut clock, "List");
    assert_eq!(character(host, ' ', 0), TAKEN);
    settle(host, &mut clock);
    assert!(shows(host, "Back"), "the List page opened");
    framebind_host_destroy(host);
}

#[test]
fn escape_goes_back_from_list() {
    let (host, mut clock) = list_host();
    assert_eq!(key(host, KEY_ESCAPE, 0), TAKEN);
    settle(host, &mut clock);
    assert!(!framebind_host_can_go_back(host), "Home is the root");
    assert!(!shows(host, "Back"), "the List page is gone");
    framebind_host_destroy(host);
}

#[test]
fn escape_on_home_is_not_handled() {
    let (host, _clock) = home_host();
    assert_eq!(key(host, KEY_ESCAPE, 0), 0, "nothing to go back to");
    assert!(!frame_due(host), "and no frame is wanted");
    framebind_host_destroy(host);
}

#[test]
fn command_bracket_goes_back() {
    let (host, mut clock) = list_host();
    assert_eq!(character(host, '[', MOD_COMMAND), TAKEN);
    settle(host, &mut clock);
    assert!(!framebind_host_can_go_back(host));
    assert!(!shows(host, "Back"), "the List page is gone");
    framebind_host_destroy(host);
}

#[test]
fn command_bracket_on_home_is_not_handled() {
    let (host, _clock) = home_host();
    assert_eq!(character(host, '[', MOD_COMMAND), 0);
    assert!(!frame_due(host), "and no frame is wanted");
    framebind_host_destroy(host);
}

#[test]
fn a_disabled_back_handler_takes_no_key() {
    // A handler that is switched off still gets an event sent to it, so the route asks
    // `can_go_back` first: Escape and Command-[ are not handled and the app hears nothing.
    APP_MODE.set(AppMode::BackDisabled);
    let (fake, _probe) = FakeBackend::new();
    let (host, _clock) = gallery_host(780, 1688, fake);
    APP_MODE.set(AppMode::Declared);
    BACK_EVENTS.with(|events| events.borrow_mut().clear());
    assert!(!framebind_host_can_go_back(host));
    assert_eq!(key(host, KEY_ESCAPE, 0), 0);
    assert_eq!(character(host, '[', MOD_COMMAND), 0);
    let heard = BACK_EVENTS.with(|events| events.borrow().len());
    assert_eq!(heard, 0, "the switched-off handler heard nothing");
    framebind_host_destroy(host);
}

#[test]
fn a_repeated_back_key_goes_back_once() {
    let (host, mut clock) = list_host();
    assert_eq!(key(host, KEY_ESCAPE, 0), TAKEN, "the first press goes back");
    settle(host, &mut clock);
    assert!(!framebind_host_can_go_back(host));
    // A second page, and the held key's repeats: none of them goes back.
    click(host, &mut clock, "List");
    assert!(framebind_host_can_go_back(host), "List is open again");
    let repeat = |code, character, modifiers| {
        framebind_host_key(host, code, character, modifiers, true, false)
    };
    for _ in 0..3 {
        assert_eq!(repeat(KEY_ESCAPE, 0, 0), 0, "a repeated Escape");
        assert_eq!(
            repeat(KEY_CHARACTER, u32::from('['), MOD_COMMAND),
            0,
            "a repeated Command-["
        );
    }
    settle(host, &mut clock);
    assert!(framebind_host_can_go_back(host), "the page stayed open");
    assert!(shows(host, "Back"));
    framebind_host_destroy(host);
}

#[test]
fn a_soft_escape_does_not_go_back() {
    // Only the text system's Backspace is soft: a soft Escape is refused, not taken as Back.
    let (host, _clock) = list_host();
    assert_eq!(framebind_host_key(host, KEY_ESCAPE, 0, 0, false, true), 0);
    assert!(framebind_host_can_go_back(host), "the page stayed open");
    assert!(!frame_due(host), "no frame is wanted");
    framebind_host_destroy(host);
}

#[test]
fn escape_in_a_field_passes_on() {
    let (host, mut clock) = name_focused();
    assert_eq!(key(host, KEY_ESCAPE, 0), 0, "the field keeps the key");
    settle(host, &mut clock);
    assert!(framebind_host_can_go_back(host), "the page is still open");
    assert_eq!(focused_label(host).as_deref(), Some("Name"));
    assert_eq!(
        character(host, '[', MOD_COMMAND),
        TAKEN,
        "Command-[ is a deliberate chord, so it goes back"
    );
    framebind_host_destroy(host);
}

#[test]
fn escape_while_composing_passes_on() {
    let (host, mut clock) = name_focused();
    edit(
        host,
        ImeEdit::Compose {
            text: "か".to_owned(),
            cursor: 1,
        },
    );
    assert_eq!(key(host, KEY_ESCAPE, 0), 0, "the input method takes it");
    assert_eq!(character(host, '[', MOD_COMMAND), 0, "and so does Back");
    settle(host, &mut clock);
    assert!(
        framebind_host_can_go_back(host),
        "the Fields page is still open"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_hardware_key_passes_on_while_composing() {
    let (host, _clock) = name_focused();
    edit(
        host,
        ImeEdit::Compose {
            text: "か".to_owned(),
            cursor: 1,
        },
    );
    for code in [KEY_LEFT, KEY_RIGHT, KEY_UP, KEY_DOWN, KEY_ENTER, KEY_TAB] {
        assert_eq!(key(host, code, 0), 0, "key {code}");
    }
    assert_eq!(character(host, ' ', 0), 0);
    assert_eq!(key(host, KEY_BACKSPACE, 0), 0, "a hardware Backspace");
    // A soft Backspace is the text system's own delete, and the app does it.
    assert_eq!(
        framebind_host_key(host, KEY_BACKSPACE, 0, 0, false, true),
        TAKEN
    );
    framebind_host_destroy(host);
}

#[test]
fn a_repeat_of_enter_clicks_once() {
    let (host, mut clock) = home_host();
    tab_to(host, &mut clock, "Add one");
    assert_eq!(counter(host), "0", "the counter starts at 0");
    assert_eq!(key(host, KEY_ENTER, 0), TAKEN);
    settle(host, &mut clock);
    assert_eq!(counter(host), "1", "the first press clicked");
    for _ in 0..3 {
        assert_eq!(
            framebind_host_key(host, KEY_ENTER, 0, 0, true, false),
            TAKEN,
            "a repeat is taken"
        );
        settle(host, &mut clock);
    }
    assert_eq!(counter(host), "1", "but clicked nothing more");
    framebind_host_destroy(host);
}

#[test]
fn tab_in_a_field_moves_the_focus() {
    let (host, mut clock) = name_focused();
    assert_eq!(focused_label(host).as_deref(), Some("Name"));
    assert_eq!(key(host, KEY_TAB, 0), TAKEN);
    settle(host, &mut clock);
    assert_eq!(focused_label(host).as_deref(), Some("Email"));
    assert_eq!(key(host, KEY_TAB, MOD_SHIFT), TAKEN, "Shift Tab goes back");
    settle(host, &mut clock);
    assert_eq!(focused_label(host).as_deref(), Some("Name"));
    framebind_host_destroy(host);
}

#[test]
fn a_character_in_a_field_is_not_handled() {
    let (host, mut clock) = name_focused();
    edit(
        host,
        ImeEdit::Commit {
            text: "ab".to_owned(),
            cursor: 1,
        },
    );
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "ab");
    for modifiers in [0, MOD_SHIFT, MOD_OPTION] {
        assert_eq!(character(host, 'c', modifiers), 0, "modifiers {modifiers}");
    }
    assert_eq!(character(host, ' ', 0), 0, "Space too");
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "ab", "the text system types it");
    framebind_host_destroy(host);
}

#[test]
fn command_left_goes_to_the_field_start() {
    let (host, mut clock) = name_focused();
    edit(
        host,
        ImeEdit::Commit {
            text: "ab".to_owned(),
            cursor: 1,
        },
    );
    // Command-Left is Home, so the caret goes to the start: Backspace then deletes nothing and
    // Delete removes the "a".
    assert_eq!(key(host, KEY_LEFT, MOD_COMMAND), TAKEN);
    assert_eq!(key(host, KEY_DELETE, 0), TAKEN);
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "b");
    framebind_host_destroy(host);
}

#[test]
fn keys_refuse_bad_values() {
    let (host, _clock) = home_host();
    let call = |code: i32, c: u32, mods: i32| framebind_host_key(host, code, c, mods, false, false);
    for bad in [-1, 15, 99, i32::MAX, i32::MIN] {
        assert_eq!(call(bad, 0, 0), 0, "key {bad}");
    }
    for bad in [16, 0x100, -1, i32::MAX, i32::MIN] {
        assert_eq!(call(KEY_TAB, 0, bad), 0, "modifiers {bad}");
    }
    for bad in [0, 0x1B, 0x7F, 0x85, 0xD800, 0xDFFF, 0x11_0000, u32::MAX] {
        assert_eq!(call(KEY_CHARACTER, bad, 0), 0, "character {bad:#X}");
    }
    assert_eq!(call(KEY_TAB, u32::from('a'), 0), 0, "a character with Tab");
    assert_eq!(call(KEY_CONTEXT_MENU, 1, 0), 0);
    let soft = |code: i32, c: u32, mods: i32| framebind_host_key(host, code, c, mods, false, true);
    assert_eq!(soft(KEY_ESCAPE, 0, 0), 0, "a soft Escape");
    assert_eq!(
        soft(KEY_CHARACTER, u32::from('a'), 0),
        0,
        "a soft character"
    );
    assert_eq!(
        soft(KEY_BACKSPACE, 0, MOD_SHIFT),
        0,
        "a soft Shift Backspace"
    );
    assert_eq!(focused_label(host), None, "nothing moved");
    assert!(!frame_due(host), "no frame is wanted");
    framebind_host_destroy(host);
}

#[test]
fn a_key_adds_no_heap_over_the_core() {
    // Home with nothing focused, then a one-line field with text and the caret in the middle:
    // the second pass counts the `ime_selection` read the route makes.
    let (host, mut clock) = home_host();
    let key_through_export = |host: i64, code: i32| {
        heap::ops_here(|| {
            assert_eq!(key(host, code, 0), TAKEN);
        })
    };
    let key_through_core = |host: i64, key: Key| {
        let mut held = host_of(host).expect("a live host");
        heap::ops_here(|| {
            assert!(
                held.core_mut()
                    .app_mut()
                    .key_event(KeyEvent::new(key, Modifiers::default()))
            );
        })
    };
    for _ in 0..3 {
        key(host, KEY_RIGHT, 0);
        framebind_host_frame(host, clock.next());
        drain_requests(host);
    }
    let through_export = key_through_export(host, KEY_RIGHT);
    framebind_host_frame(host, clock.next());
    drain_requests(host);
    let through_core = key_through_core(host, Key::Right);
    assert!(through_core > 0, "a focus move allocates, so counts differ");
    assert_eq!(through_export, through_core, "the export adds nothing");
    framebind_host_destroy(host);

    let (host, mut clock) = name_focused();
    edit(
        host,
        ImeEdit::Commit {
            text: "abcdefgh".to_owned(),
            cursor: 1,
        },
    );
    for _ in 0..2 {
        key(host, KEY_LEFT, 0);
        framebind_host_frame(host, clock.next());
        drain_requests(host);
    }
    let through_export = key_through_export(host, KEY_LEFT);
    framebind_host_frame(host, clock.next());
    drain_requests(host);
    let through_core = key_through_core(host, Key::Left);
    assert!(through_core > 0, "a caret move allocates");
    assert_eq!(through_export, through_core, "the field read adds nothing");
    framebind_host_destroy(host);
}

#[test]
fn a_handled_key_leaves_no_frame_at_rest() {
    let (host, mut clock) = home_host();
    assert_eq!(key(host, KEY_RIGHT, 0), TAKEN);
    settle(host, &mut clock);
    assert!(
        !framebind_host_frame(host, clock.next()),
        "no frame at rest"
    );
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "no timer");
    assert!(!frame_due(host), "no frame due");
    framebind_host_destroy(host);

    // A key that goes Back: the page is gone and nothing is owed afterwards.
    let (host, mut clock) = list_host();
    assert_eq!(key(host, KEY_ESCAPE, 0), TAKEN);
    settle(host, &mut clock);
    assert!(!framebind_host_can_go_back(host), "the page went back");
    assert!(
        !framebind_host_frame(host, clock.next()),
        "no frame at rest"
    );
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "no timer");
    assert!(!frame_due(host), "no frame due");
    framebind_host_destroy(host);
}

#[test]
fn the_field_read_sees_a_composing_range() {
    // The route reads the field's composing range: with none a hardware Backspace is the app's,
    // with one it is the input method's.
    let (host, mut clock) = name_focused();
    edit(
        host,
        ImeEdit::Commit {
            text: "ab".to_owned(),
            cursor: 1,
        },
    );
    assert_eq!(key(host, KEY_BACKSPACE, 0), TAKEN, "not composing");
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "a");
    edit(
        host,
        ImeEdit::Compose {
            text: "か".to_owned(),
            cursor: 1,
        },
    );
    assert_eq!(key(host, KEY_BACKSPACE, 0), 0, "composing");
    framebind_host_destroy(host);
}

#[test]
fn control_and_command_combinations_pass_on() {
    // A field has the focus, so the app would take Command-Left and Option-Left: the combinations
    // below are the system's and must reach no field edit.
    let (host, _clock) = name_focused();
    assert_eq!(key(host, KEY_LEFT, MOD_COMMAND | MOD_OPTION), 0);
    assert_eq!(key(host, KEY_LEFT, MOD_COMMAND | MOD_CONTROL), 0);
    assert_eq!(key(host, KEY_LEFT, MOD_OPTION | MOD_CONTROL), 0);
    assert_eq!(character(host, 'a', MOD_CONTROL), 0, "Control A");
    assert_eq!(character(host, 'z', MOD_COMMAND), 0, "Command Z");
    assert_eq!(key(host, KEY_BACKSPACE, MOD_OPTION), 0, "Option Backspace");
    assert_eq!(key(host, KEY_ESCAPE, MOD_COMMAND), 0, "Command Escape");
    assert!(!frame_due(host), "no frame is wanted");
    framebind_host_destroy(host);
}

#[test]
fn a_character_types_without_the_text_view() {
    // The text view does not hold the keyboard (the user hid it, or the system took it): the
    // app types the character itself, so the press is not lost.
    let (host, mut clock) = name_focused();
    framebind_host_text_view(host, false);
    assert_eq!(character(host, 'x', 0), TAKEN);
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "x");
    assert_eq!(key(host, KEY_ESCAPE, 0), 0, "Escape stays with the field");
    framebind_host_text_view(host, true);
    assert_eq!(character(host, 'y', 0), 0, "the text system types it now");
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "x");
    framebind_host_destroy(host);
}

/// The Name field holding "hello", all of it selected, its menu opened by the context-menu key, the
/// text input view holding the keyboard, every request taken.
fn menu_opened() -> (i64, Clock) {
    let (host, mut clock) = name_focused();
    edit(
        host,
        ImeEdit::Commit {
            text: "hello".to_owned(),
            cursor: 1,
        },
    );
    edit(host, ImeEdit::SetSelection { start: 0, end: 5 });
    settle(host, &mut clock);
    assert_ne!(key(host, KEY_CONTEXT_MENU, 0) & KEY_HANDLED, 0);
    settle(host, &mut clock);
    assert!(shows(host, "Copy"), "the menu is open");
    drain_requests(host);
    (host, clock)
}

#[test]
fn escape_closes_a_fields_menu_before_back() {
    let (host, mut clock) = menu_opened();
    assert_ne!(key(host, KEY_ESCAPE, 0) & KEY_HANDLED, 0, "the menu's");
    settle(host, &mut clock);
    assert!(!shows(host, "Copy"), "it closed");
    assert!(shows(host, "Email"), "the page stays");
    assert_eq!(focused_label(host).as_deref(), Some("Name"));
    // With no menu Escape is the text system's again, and the field keeps the focus.
    assert_eq!(key(host, KEY_ESCAPE, 0), 0);
    settle(host, &mut clock);
    assert!(shows(host, "Email"), "and no Back");
    framebind_host_destroy(host);
}

#[test]
fn space_chooses_in_a_fields_menu() {
    let (host, mut clock) = menu_opened();
    assert_ne!(character(host, ' ', 0) & KEY_HANDLED, 0);
    settle(host, &mut clock);
    assert!(!shows(host, "Copy"), "chosen");
    assert_eq!(field_text(host, "Name"), "hello", "no space was typed");
    // Closed, a space is the text system's to type, as a letter is while the menu shows.
    assert_eq!(character(host, ' ', 0), 0);
    framebind_host_destroy(host);

    let (host, _clock) = menu_opened();
    assert_eq!(character(host, 'a', 0), 0, "a letter is never the menu's");
    framebind_host_destroy(host);
}

#[test]
fn a_composition_keeps_escape_from_the_menu() {
    let (host, mut clock) = menu_opened();
    edit(
        host,
        ImeEdit::Compose {
            text: "ni".to_owned(),
            cursor: 1,
        },
    );
    settle(host, &mut clock);
    assert_eq!(key(host, KEY_ESCAPE, 0), 0, "the input method's");
    framebind_host_destroy(host);
}

#[test]
fn an_escape_a_menu_leaves_goes_nowhere_back() {
    // The field has the focus, and Escape leaves a focused field where it is.
    APP_MODE.set(AppMode::IdleMenu);
    let (fake, _probe) = FakeBackend::new();
    let (host, _clock) = gallery_host(780, 1688, fake);
    APP_MODE.set(AppMode::Declared);
    super::back::recorded();
    assert!(framebind_host_can_go_back(host));
    assert_eq!(key(host, KEY_ESCAPE, 0), 0);
    assert_eq!(super::back::recorded(), []);
    framebind_host_destroy(host);
}
