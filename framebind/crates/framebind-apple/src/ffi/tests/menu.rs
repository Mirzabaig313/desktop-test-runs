//! What a Mac's menu bar may offer (`framebind_host_menu_enabled`), read beside what each item
//! then does: on the gallery's Fields page, on its wide form with a sidebar, and on an app with a
//! shortcut of its own.

use super::input::{commit, info, of_kind, send, take_all_keeping_copy};
use super::secrets::password_with;
use super::*;
use crate::codes::{
    DENSITY_COMPACT, EDIT_COMPOSE, EDIT_MENU, EDIT_SET_SELECTION, KEY_CHARACTER, KEY_HANDLED,
    KEY_TAB, MENU_COPY, MENU_CUT, MENU_ENABLED_BACK, MENU_ENABLED_COPY, MENU_ENABLED_CUT,
    MENU_ENABLED_PASTE, MENU_ENABLED_SELECT_ALL, MENU_ENABLED_SIDEBAR, MOD_COMMAND, MOD_CONTROL,
    REQUEST_COPY,
};

const EDITING: u32 =
    MENU_ENABLED_CUT | MENU_ENABLED_COPY | MENU_ENABLED_PASTE | MENU_ENABLED_SELECT_ALL;

fn enabled(host: i64) -> u32 {
    framebind_host_menu_enabled(host)
}

/// The Edit items alone: the Fields page is a page the app can also go back from.
fn editing(host: i64) -> u32 {
    enabled(host) & EDITING
}

/// The app of `mode`, drawing into a fake backend as a Mac window of 900 by 800 dp.
fn mac_window(mode: AppMode) -> (i64, Clock) {
    mac_window_of(mode, Size { w: 1800, h: 1600 })
}

/// The app of `mode` in a Mac window of `size`, in px at `SCALE`.
fn mac_window_of(mode: AppMode, size: Size) -> (i64, Clock) {
    APP_MODE.set(mode);
    let host = new_host();
    APP_MODE.set(AppMode::Declared);
    framebind_host_set_density(host, DENSITY_COMPACT);
    let (fake, _probe) = FakeBackend::new();
    let clock = draw_into(host, size, fake);
    (host, clock)
}

fn control_command_s(host: i64) -> i32 {
    let mods = MOD_CONTROL | MOD_COMMAND;
    framebind_host_key(host, KEY_CHARACTER, u32::from('s'), mods, false, false)
}

#[test]
fn no_focus_enables_nothing() {
    let (host, _clock) = fields_host();
    assert_eq!(editing(host), 0);
    // And what is off does nothing when it is sent anyway.
    assert!(!send(host, EDIT_MENU, "", i64::from(MENU_COPY), 0));
    assert_eq!(take_all_keeping_copy(host).len(), 0);
    framebind_host_destroy(host);
}

#[test]
fn the_focused_field_enables_its_items() {
    let (host, mut clock) = name_focused();
    assert_eq!(editing(host), MENU_ENABLED_PASTE, "an empty field");
    commit(host, "hello");
    assert_eq!(editing(host), MENU_ENABLED_PASTE | MENU_ENABLED_SELECT_ALL);
    send(host, EDIT_SET_SELECTION, "", 0, 5);
    assert_eq!(editing(host), EDITING);
    // Tab goes through the fields to a button, which takes the focus and no text.
    for _ in 0..40 {
        if info(host).is_none() {
            break;
        }
        framebind_host_key(host, KEY_TAB, 0, 0, false, false);
        settle(host, &mut clock);
    }
    assert!(focused_label(host).is_some() && info(host).is_none());
    assert_eq!(editing(host), 0, "a button's focus has none");
    framebind_host_destroy(host);
}

#[test]
fn a_password_enables_no_copy_and_no_cut() {
    for reveal in [false, true] {
        let (host, _clock) = password_with("hunter2", reveal);
        send(host, EDIT_SET_SELECTION, "", 0, 7);
        take_all_keeping_copy(host);
        assert_eq!(
            editing(host),
            MENU_ENABLED_PASTE | MENU_ENABLED_SELECT_ALL,
            "revealed {reveal}"
        );
        for action in [MENU_COPY, MENU_CUT] {
            send(host, EDIT_MENU, "", i64::from(action), 0);
            let copies = of_kind(&take_all_keeping_copy(host), REQUEST_COPY);
            assert!(copies.is_empty(), "and neither does anything");
        }
        framebind_host_destroy(host);
    }
}

#[test]
fn a_composition_turns_the_items_off() {
    let (host, _clock) = name_focused();
    commit(host, "hello");
    send(host, EDIT_COMPOSE, "ni", 1, 0);
    assert_eq!(enabled(host), 0);
    framebind_host_destroy(host);
}

#[test]
fn an_apps_own_shortcut_enables_its_item() {
    SHORTCUTS.set(0);
    let (host, _clock) = mac_window(AppMode::CopyShortcut);
    assert_eq!(enabled(host), MENU_ENABLED_COPY, "Control-C alone is bound");
    let answer = framebind_host_key(
        host,
        KEY_CHARACTER,
        u32::from('c'),
        MOD_COMMAND,
        false,
        false,
    );
    assert_ne!(
        answer & KEY_HANDLED,
        0,
        "Command-C is how the shell sends it"
    );
    assert_eq!(SHORTCUTS.get(), 1);
    framebind_host_destroy(host);
}

#[test]
fn the_sidebar_item_follows_the_window() {
    let (host, _clock) = mac_window(AppMode::Declared);
    assert_eq!(enabled(host), MENU_ENABLED_SIDEBAR);
    framebind_host_destroy(host);
    // A phone's form has no sidebar: its key is nobody's.
    let (phone, _phone_clock) = home_host();
    assert_eq!(enabled(phone), 0);
    assert_eq!(control_command_s(phone), 0);
    framebind_host_destroy(phone);
}

#[test]
fn a_narrow_window_shows_the_sidebar_over_the_page() {
    let (host, mut clock) = mac_window_of(AppMode::Declared, Size { w: 1000, h: 1600 });
    // The home screen has the pane's title too; this page has not.
    click(host, &mut clock, "Fields");
    assert!(!shows(host, "Gallery"), "no room beside the page");
    assert_ne!(enabled(host) & MENU_ENABLED_SIDEBAR, 0);
    assert_ne!(control_command_s(host) & KEY_HANDLED, 0);
    settle(host, &mut clock);
    assert!(shows(host, "Gallery"), "the pane is over the page");
    framebind_host_destroy(host);
}

#[test]
fn control_command_s_hides_and_shows_the_sidebar() {
    let (host, mut clock) = mac_window(AppMode::Declared);
    click(host, &mut clock, "Fields");
    assert!(
        shows(host, "Gallery"),
        "the pane's title, which this page has not"
    );
    for shown in [false, true] {
        assert_ne!(control_command_s(host) & KEY_HANDLED, 0);
        settle(host, &mut clock);
        assert_eq!(shows(host, "Gallery"), shown);
        assert_eq!(enabled(host), MENU_ENABLED_SIDEBAR, "also while hidden");
    }
    framebind_host_destroy(host);
}

#[test]
fn control_command_s_works_in_a_field() {
    let (host, mut clock) = mac_window(AppMode::Declared);
    click(host, &mut clock, "Fields");
    click(host, &mut clock, "Name");
    framebind_host_text_view(host, true);
    assert_eq!(
        enabled(host),
        MENU_ENABLED_PASTE | MENU_ENABLED_SIDEBAR,
        "the field's items and the sidebar's"
    );
    assert_ne!(control_command_s(host) & KEY_HANDLED, 0);
    settle(host, &mut clock);
    assert!(!shows(host, "Gallery"), "the pane went");
    assert_eq!(
        info(host).map(|i| i.len_utf16),
        Some(0),
        "nothing was typed"
    );
    framebind_host_destroy(host);
}

#[test]
fn the_menu_question_allocates_nothing() {
    let (host, _clock) = password_with("hunter2", false);
    framebind_host_menu_enabled(host);
    let ops = heap::ops_here(|| {
        framebind_host_menu_enabled(host);
    });
    assert_eq!(ops, 0);
    framebind_host_destroy(host);
    let gone = [0, host];
    for handle in gone {
        assert_eq!(framebind_host_menu_enabled(handle), 0);
    }
}

#[test]
fn the_back_item_follows_the_page() {
    let (host, mut clock) = list_host();
    let command_bracket = |host| {
        framebind_host_key(
            host,
            KEY_CHARACTER,
            u32::from('['),
            MOD_COMMAND,
            false,
            false,
        )
    };
    assert_eq!(enabled(host), MENU_ENABLED_BACK, "a page is open");
    assert_ne!(command_bracket(host) & KEY_HANDLED, 0);
    settle(host, &mut clock);
    assert_eq!(enabled(host), 0, "the home screen");
    assert_eq!(command_bracket(host), 0);
    framebind_host_destroy(host);
}

#[test]
fn a_shown_password_offers_no_copy_in_its_own_menu() {
    // The Mac drops that copy, so an item for it would do nothing (D-SEC-21).
    for iphone in [false, true] {
        let (host, mut clock) = password_with("hunter2", true);
        if iphone {
            host_of(host).expect("a live host").pretend_iphone(true);
        }
        let at = middle_px(host, "Password");
        framebind_host_secondary_click(host, at.0, at.1, clock.next());
        settle(host, &mut clock);
        send(host, EDIT_SET_SELECTION, "", 0, 7);
        settle(host, &mut clock);
        assert!(shows(host, "Paste"), "the menu is open");
        assert_eq!(shows(host, "Copy"), iphone);
        framebind_host_destroy(host);
    }
}
