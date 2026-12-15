use super::*;

mod kotlin_twins;
mod request_codes;

fn config(kind: InputKind) -> InputConfig {
    InputConfig::new(kind, EnterAction::Default, true, Capitalize::None)
}

const ALWAYS: i32 = IME_FLAG_NO_EXTRACT_UI | IME_FLAG_NO_FULLSCREEN;

/// [`editor_info_maps_each_input_kind`], the secret kinds, the config's suggestions and
/// capitals, and the Enter actions.
fn assert_secrets_suggestions_and_actions_map() {
    // A secret: no suggestions and no learning, even when the config would allow them.
    let mut masked = config(InputKind::Secret { revealed: false });
    masked.capitalize = Capitalize::Sentences;
    let secret_options = ALWAYS | IME_FLAG_NO_PERSONALIZED_LEARNING;
    assert_eq!(
        editor_info(&masked),
        (
            TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_PASSWORD | TYPE_TEXT_FLAG_NO_SUGGESTIONS,
            secret_options
        )
    );
    assert_eq!(
        editor_info(&config(InputKind::Secret { revealed: true })),
        (
            TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_VISIBLE_PASSWORD | TYPE_TEXT_FLAG_NO_SUGGESTIONS,
            secret_options
        )
    );

    // The config's suggestions and capitals.
    let mut plain = config(InputKind::Text);
    plain.suggestions = false;
    plain.capitalize = Capitalize::Sentences;
    assert_eq!(
        editor_info(&plain).0,
        TYPE_CLASS_TEXT | TYPE_TEXT_FLAG_NO_SUGGESTIONS | TYPE_TEXT_FLAG_CAP_SENTENCES
    );
    let mut words = config(InputKind::Multiline);
    words.capitalize = Capitalize::Words;
    assert_eq!(
        editor_info(&words).0,
        TYPE_CLASS_TEXT | TYPE_TEXT_FLAG_MULTI_LINE | TYPE_TEXT_FLAG_CAP_WORDS
    );

    for (action, code) in [
        (EnterAction::Default, IME_ACTION_UNSPECIFIED),
        (EnterAction::Done, IME_ACTION_DONE),
        (EnterAction::Next, IME_ACTION_NEXT),
        (EnterAction::Go, IME_ACTION_GO),
        (EnterAction::Search, IME_ACTION_SEARCH),
        (EnterAction::Send, IME_ACTION_SEND),
    ] {
        let mut c = config(InputKind::Text);
        c.action = action;
        assert_eq!(editor_info(&c).1, ALWAYS | code, "{action:?}");
        // And back, as `performEditorAction` sends it.
        assert_eq!(
            ime_edit(OP_ACTION, None, code, 0),
            Some(ImeEdit::Action(action)),
            "{action:?}"
        );
    }
}

#[test]
fn editor_info_maps_each_input_kind() {
    assert_eq!(
        editor_info(&config(InputKind::Text)),
        (TYPE_CLASS_TEXT, ALWAYS)
    );
    assert_eq!(
        editor_info(&config(InputKind::Multiline)),
        (
            TYPE_CLASS_TEXT | TYPE_TEXT_FLAG_MULTI_LINE,
            ALWAYS | IME_FLAG_NO_ENTER_ACTION
        )
    );
    assert_eq!(
        editor_info(&config(InputKind::Email)),
        (TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_EMAIL_ADDRESS, ALWAYS)
    );
    assert_eq!(
        editor_info(&config(InputKind::Url)),
        (TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_URI, ALWAYS)
    );
    assert_eq!(
        editor_info(&config(InputKind::Number)),
        (TYPE_CLASS_NUMBER, ALWAYS)
    );

    assert_secrets_suggestions_and_actions_map();
}

fn mods(shift: bool, ctrl: bool, alt: bool, meta: bool) -> Modifiers {
    Modifiers {
        shift,
        ctrl,
        alt,
        meta,
    }
}

/// [`key_codes_map_to_keys`], Ctrl with a letter, printable characters, the context-menu
/// key, and what is not a key of ours.
fn assert_ctrl_letters_characters_and_menu_keys_map() {
    let none = Modifiers::default();
    // Ctrl+A, C, X and V from the key code, whatever character the layout gives.
    for (code, c) in [
        (KEYCODE_A, 'a'),
        (KEYCODE_C, 'c'),
        (KEYCODE_X, 'x'),
        (KEYCODE_V, 'v'),
    ] {
        assert_eq!(
            key(code, META_CTRL_ON, 0),
            Some((Key::Char(c), mods(false, true, false, false))),
            "{c}"
        );
    }
    assert_eq!(
        key(KEYCODE_A, META_CTRL_ON | META_SHIFT_ON, 'A' as i32),
        Some((Key::Char('a'), mods(true, true, false, false)))
    );
    assert_eq!(
        key(KEYCODE_Z, META_CTRL_ON, 0),
        Some((Key::Char('z'), mods(false, true, false, false)))
    );

    // A printable character, as the layout resolved it (shift applied).
    assert_eq!(
        key(KEYCODE_A, META_SHIFT_ON, 'A' as i32),
        Some((Key::Char('A'), mods(true, false, false, false)))
    );
    assert_eq!(key(0, 0, 'é' as i32), Some((Key::Char('é'), none)));

    // The context-menu key: Menu, or Shift+F10 (F10 alone is no key of ours).
    assert_eq!(key(KEYCODE_MENU, 0, 0), Some((Key::ContextMenu, none)));
    assert_eq!(
        key(KEYCODE_F10, META_SHIFT_ON, 0),
        Some((Key::ContextMenu, mods(true, false, false, false)))
    );
    assert_eq!(key(KEYCODE_F10, 0, 0), None);
    assert_eq!(key(0, 0, 0x1F44D), Some((Key::Char('👍'), none)));

    // No character, a control character, a dead key, a surrogate or out of range: not ours.
    const BACK: i32 = 4;
    for (code, unicode) in [
        (BACK, 0),
        (KEYCODE_A, 0),
        (0, 0x7),
        (0, 0x8000_0000_u32 as i32 | 0x301),
        (0, 0xD800),
        (0, 0x11_0000),
        (0, -1),
    ] {
        assert_eq!(key(code, 0, unicode), None, "{code} {unicode:#x}");
    }
}

#[test]
fn key_codes_map_to_keys() {
    let none = Modifiers::default();
    for (code, want) in [
        (KEYCODE_DEL, Key::Backspace),
        (KEYCODE_FORWARD_DEL, Key::Delete),
        (KEYCODE_ENTER, Key::Enter),
        (KEYCODE_NUMPAD_ENTER, Key::Enter),
        // A D-pad's centre button clicks, as Enter does.
        (KEYCODE_DPAD_CENTER, Key::Enter),
        (KEYCODE_TAB, Key::Tab),
        (KEYCODE_ESCAPE, Key::Escape),
        (KEYCODE_DPAD_LEFT, Key::Left),
        (KEYCODE_DPAD_RIGHT, Key::Right),
        (KEYCODE_DPAD_UP, Key::Up),
        (KEYCODE_DPAD_DOWN, Key::Down),
        (KEYCODE_MOVE_HOME, Key::Home),
        (KEYCODE_MOVE_END, Key::End),
    ] {
        // A named key wins over the character it carries (Enter's '\n', Tab's '\t').
        assert_eq!(key(code, 0, 10), Some((want, none)), "{code}");
    }

    // Shift, Ctrl, Alt and Meta from the meta state.
    assert_eq!(
        key(KEYCODE_DPAD_LEFT, META_SHIFT_ON | META_CTRL_ON, 0),
        Some((Key::Left, mods(true, true, false, false)))
    );
    assert_eq!(
        key(KEYCODE_DPAD_RIGHT, META_ALT_ON | META_META_ON, 0),
        Some((Key::Right, mods(false, false, true, true)))
    );

    assert_ctrl_letters_characters_and_menu_keys_map();
}

#[test]
fn page_keys_map_from_android_key_codes() {
    // `KeyEvent.KEYCODE_PAGE_UP` and `KEYCODE_PAGE_DOWN`, as the SDK numbers them.
    assert_eq!((KEYCODE_PAGE_UP, KEYCODE_PAGE_DOWN), (92, 93));
    let none = Modifiers::default();
    assert_eq!(key(KEYCODE_PAGE_UP, 0, 0), Some((Key::PageUp, none)));
    assert_eq!(key(KEYCODE_PAGE_DOWN, 0, 0), Some((Key::PageDown, none)));
    assert_eq!(
        key(KEYCODE_PAGE_DOWN, META_SHIFT_ON, 0),
        Some((Key::PageDown, mods(true, false, false, false))),
        "Shift reaches the app"
    );
}

#[test]
fn an_unknown_key_code_stays_unmapped() {
    // Keys with no character that the app has no name for: Back, Volume Up, the codes on
    // either side of Page Up and Page Down, a media key, and codes no SDK has.
    const BACK: i32 = 4;
    const VOLUME_UP: i32 = 24;
    const MUTE: i32 = 91;
    const PICTSYMBOLS: i32 = 94;
    const MEDIA_PLAY: i32 = 126;
    for code in [
        BACK,
        VOLUME_UP,
        MUTE,
        PICTSYMBOLS,
        MEDIA_PLAY,
        10_000,
        -1,
        i32::MIN,
        i32::MAX,
    ] {
        assert_eq!(key(code, 0, 0), None, "{code}");
    }
}

const KEYCODE_E: i32 = 33;
const KEYCODE_GRAVE: i32 = 68;
const KEYCODE_EQUALS: i32 = 70;
const KEYCODE_SHIFT_LEFT: i32 = 59;
const KEYCODE_SPACE: i32 = 62;
const ACUTE: char = '\u{00B4}';

/// `getUnicodeChar` for a dead key with `accent`.
fn dead(accent: char) -> i32 {
    COMBINING_ACCENT | accent as i32
}

/// A machine holding ´ (as on a German layout's dead key next to Backspace).
fn holding_acute() -> DeadKeys {
    let mut d = DeadKeys::default();
    assert_eq!(
        d.press(KEYCODE_EQUALS, 0, dead(ACUTE), false, true),
        DeadStep::Hold {
            commit: None,
            accent: ACUTE
        }
    );
    assert_eq!(d.held(), Some(ACUTE));
    d
}

#[test]
fn dead_key_then_a_letter_composes() {
    let mut d = holding_acute();
    assert_eq!(
        d.press(KEYCODE_E, 0, 'e' as i32, false, true),
        DeadStep::Commit('é')
    );
    assert_eq!(d.held(), None);
    assert_eq!(
        d.press(KEYCODE_E, 0, 'e' as i32, false, true),
        DeadStep::Key,
        "the next e is plain"
    );

    // Shift comes down between the accent and the letter, and leaves it held.
    let mut d = holding_acute();
    assert_eq!(
        d.press(KEYCODE_SHIFT_LEFT, META_SHIFT_ON, 0, false, true),
        DeadStep::Key
    );
    assert_eq!(d.held(), Some(ACUTE));
    assert_eq!(
        d.press(KEYCODE_E, META_SHIFT_ON, 'E' as i32, false, true),
        DeadStep::Commit('É')
    );
}

#[test]
fn dead_key_twice_or_then_space_gives_the_accent() {
    let mut d = holding_acute();
    assert_eq!(
        d.press(KEYCODE_EQUALS, 0, dead(ACUTE), false, true),
        DeadStep::Commit(ACUTE)
    );
    assert_eq!(d.held(), None);

    let mut d = holding_acute();
    assert_eq!(
        d.press(KEYCODE_SPACE, 0, ' ' as i32, false, true),
        DeadStep::Commit(ACUTE)
    );
    assert_eq!(d.held(), None);
}

#[test]
fn another_dead_key_commits_the_first_and_holds_itself() {
    let mut d = holding_acute();
    assert_eq!(
        d.press(KEYCODE_GRAVE, 0, dead('`'), false, true),
        DeadStep::Hold {
            commit: Some(ACUTE),
            accent: '`'
        }
    );
    assert_eq!(d.held(), Some('`'));
    assert_eq!(
        d.press(KEYCODE_E, 0, 'e' as i32, false, true),
        DeadStep::Commit('è')
    );
}

#[test]
fn a_letter_that_does_not_combine_gives_both() {
    let mut d = holding_acute();
    assert_eq!(
        d.press(KEYCODE_E, 0, 'q' as i32, false, true),
        DeadStep::AccentThenKey(ACUTE)
    );
    assert_eq!(d.held(), None);
}

#[test]
fn plain_backspace_takes_the_accent_back() {
    let mut d = holding_acute();
    assert_eq!(d.press(KEYCODE_DEL, 0, 0, false, true), DeadStep::Cancel);
    assert_eq!(d.held(), None);
    // With a modifier it is another key: the accent goes in, then that key.
    for meta in [META_CTRL_ON, META_ALT_ON, META_SHIFT_ON, META_META_ON] {
        let mut d = holding_acute();
        assert_eq!(
            d.press(KEYCODE_DEL, meta, 0, false, true),
            DeadStep::AccentThenKey(ACUTE),
            "{meta:#x}"
        );
    }
}

#[test]
fn keys_without_a_character_and_shortcuts_follow_the_accent() {
    // Escape (unhandled by the app, so it still reaches the platform), an arrow, Enter.
    for (code, unicode) in [
        (KEYCODE_ESCAPE, 0),
        (KEYCODE_DPAD_LEFT, 0),
        (KEYCODE_ENTER, 10),
    ] {
        let mut d = holding_acute();
        assert_eq!(
            d.press(code, 0, unicode, false, true),
            DeadStep::AccentThenKey(ACUTE),
            "{code}"
        );
    }
    // Ctrl+C and Meta+E: shortcuts, never combined, whatever character the layout gives.
    let mut d = holding_acute();
    assert_eq!(
        d.press(KEYCODE_C, META_CTRL_ON, 'c' as i32, false, true),
        DeadStep::AccentThenKey(ACUTE)
    );
    let mut d = holding_acute();
    assert_eq!(
        d.press(KEYCODE_E, META_META_ON, 'e' as i32, false, true),
        DeadStep::AccentThenKey(ACUTE)
    );
    // Alt (AltGr on many layouts) still types characters, so it combines.
    let mut d = holding_acute();
    assert_eq!(
        d.press(KEYCODE_E, META_ALT_ON, 'e' as i32, false, true),
        DeadStep::Commit('é')
    );
}

#[test]
fn a_held_dead_keys_repeats_change_nothing() {
    let mut d = holding_acute();
    for _ in 0..3 {
        assert_eq!(
            d.press(KEYCODE_EQUALS, 0, dead(ACUTE), true, true),
            DeadStep::Repeat
        );
    }
    assert_eq!(d.held(), Some(ACUTE));
    assert_eq!(
        d.press(KEYCODE_E, 0, 'e' as i32, false, true),
        DeadStep::Commit('é')
    );
}

#[test]
fn a_dead_key_with_no_field_goes_on_as_it_came() {
    let mut d = DeadKeys::default();
    assert_eq!(
        d.press(KEYCODE_EQUALS, 0, dead(ACUTE), false, false),
        DeadStep::Key
    );
    assert_eq!(d.held(), None);
    // A held one ends too.
    let mut d = holding_acute();
    assert_eq!(
        d.press(KEYCODE_GRAVE, 0, dead('`'), false, false),
        DeadStep::Key
    );
    assert_eq!(d.held(), None);
    // Either way the key itself types nothing.
    assert_eq!(key(KEYCODE_EQUALS, 0, dead(ACUTE)), None);
    // A malformed one (no accent, or a control character) is not held.
    let mut d = DeadKeys::default();
    assert_eq!(d.press(0, 0, COMBINING_ACCENT, false, true), DeadStep::Key);
    assert_eq!(d.press(0, 0, dead('\u{7}'), false, true), DeadStep::Key);
    assert_eq!(d.held(), None);
}

#[test]
fn dead_char_matches_key_character_map() {
    for (accent, c, want) in [
        (ACUTE, 'e', Some('é')),
        (ACUTE, 'E', Some('É')),
        (ACUTE, ACUTE, Some(ACUTE)),
        (ACUTE, ' ', Some(ACUTE)),
        (ACUTE, 'q', None),
        ('\u{02CB}', 'a', Some('à')),
        ('`', 'a', Some('à')),
        ('^', 'o', Some('ô')),
        ('~', 'n', Some('ñ')),
        ('\u{00A8}', 'u', Some('ü')),
        ('"', 'u', Some('ü')),
        ('\'', 'e', Some('é')),
        ('\u{02C7}', 's', Some('š')),
        ('\u{00B8}', 'c', Some('ç')),
        ('\u{02DA}', 'a', Some('å')),
        ('\u{02DB}', 'a', Some('ą')),
        ('-', 'd', Some('đ')),
        ('-', 'L', Some('Ł')),
        ('-', 'o', Some('ø')),
        ('-', 'x', None),
        ('.', 'z', Some('ẓ')),
        // Not an accent Android knows: nothing combines, but twice still gives it.
        ('§', 'a', None),
        ('§', '§', Some('§')),
        // ¨ then ´ is Greek dialytika tonos, as NFC makes it; ^ then ´ is nothing.
        (ACUTE, '\u{00A8}', Some('\u{0385}')),
        (ACUTE, '^', None),
    ] {
        assert_eq!(dead_char(accent, c), want, "{accent} {c}");
    }
}

/// [`edits_decode_with_their_values_checked`], the batch ends, reset, the menu actions and
/// the text queries.
fn assert_batches_menus_and_text_queries_decode() {
    assert_eq!(ime_edit(OP_END_BATCH, None, 0, 0), Some(ImeEdit::EndBatch));
    assert_eq!(ime_edit(OP_RESET, None, 0, 0), Some(ImeEdit::Reset));
    assert_eq!(ime_edit(12, None, 0, 0), None, "the op after the last");
    for (a, m) in [
        (MENU_CUT, MenuAction::Cut),
        (MENU_COPY, MenuAction::Copy),
        (MENU_PASTE, MenuAction::Paste),
        (MENU_SELECT_ALL, MenuAction::SelectAll),
    ] {
        assert_eq!(ime_edit(OP_MENU, None, a, 0), Some(ImeEdit::Menu(m)));
    }

    assert_eq!(ime_text(TEXT_BEFORE, 5), Some(ImeText::Before(5)));
    assert_eq!(ime_text(TEXT_AFTER, 0), Some(ImeText::After(0)));
    assert_eq!(
        ime_text(TEXT_BEFORE, i32::MAX),
        Some(ImeText::Before(32 * 1024)),
        "capped at 64 KiB of UTF-16"
    );
    assert_eq!(ime_text(TEXT_SELECTED, -1), Some(ImeText::Selected));
    for (which, n) in [(TEXT_BEFORE, -1), (TEXT_AFTER, i32::MIN), (3, 1), (-1, 1)] {
        assert_eq!(ime_text(which, n), None, "{which} {n}");
    }
}

#[test]
fn edits_decode_with_their_values_checked() {
    let units = |s: &str| s.encode_utf16().collect::<Vec<_>>();
    let hi = units("hi");
    assert_eq!(
        ime_edit(OP_COMMIT, Some(&hi), -3, -9),
        Some(ImeEdit::Commit {
            text: "hi".into(),
            cursor: -3
        }),
        "a commit's cursor may be negative; b is unused"
    );
    assert_eq!(
        ime_edit(OP_COMPOSE, Some(&hi), 1, 0),
        Some(ImeEdit::Compose {
            text: "hi".into(),
            cursor: 1
        })
    );
    assert_eq!(
        ime_edit(OP_COMPOSE_REGION, None, 4, 1),
        Some(ImeEdit::ComposeRegion { start: 4, end: 1 })
    );
    assert_eq!(
        ime_edit(OP_FINISH_COMPOSING, None, -1, -1),
        Some(ImeEdit::FinishComposing)
    );
    assert_eq!(
        ime_edit(OP_DELETE_SURROUNDING, None, 2, 0),
        Some(ImeEdit::DeleteSurrounding {
            before: 2,
            after: 0
        })
    );
    assert_eq!(
        ime_edit(OP_DELETE_SURROUNDING_CODE_POINTS, None, 0, 3),
        Some(ImeEdit::DeleteSurroundingCodePoints {
            before: 0,
            after: 3
        })
    );
    assert_eq!(
        ime_edit(OP_SET_SELECTION, None, 1, 2),
        Some(ImeEdit::SetSelection { start: 1, end: 2 })
    );
    assert_eq!(
        ime_edit(OP_BEGIN_BATCH, None, 0, 0),
        Some(ImeEdit::BeginBatch)
    );
    assert_batches_menus_and_text_queries_decode();
}
