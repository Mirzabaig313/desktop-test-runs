//! The layout and the compose table against the installed `libxkbcommon`: a small keymap of the
//! test's own, with its own types (the context follows no `include`), and the compose table of a
//! UTF-8 locale, which needs X11's Compose files (Debian's `libx11-data`).

use framebind_core::Modifiers;

use super::Xkb;
use crate::wayland::keyboard::keys::{DEAD_ACUTE, KP_0, KP_INSERT, SHIFT_L};
use crate::wayland::keyboard::{ComposeKeys, Fed, KeyLayout, ModifierMasks, PressedKey};

/// Two layouts: a Latin one with `€` on AltGr and E, and a Greek one. Evdev codes: 2 the digit 1,
/// 16 `q`, 17 `w`, 18 `e`, 30 `a`, 42 Shift, 46 `c`, 82 keypad 0.
const KEYMAP: &str = r#"xkb_keymap {
xkb_keycodes "test" {
    minimum = 8;
    maximum = 255;
    <AE01> = 10;
    <AD01> = 24;
    <AD02> = 25;
    <AD03> = 26;
    <AC01> = 38;
    <LFSH> = 50;
    <AB03> = 54;
    <KP0> = 90;
};
xkb_types "test" {
    type "ONE_LEVEL" {
        modifiers = none;
    };
    type "TWO_LEVEL" {
        modifiers = Shift;
        map[Shift] = Level2;
    };
    type "ALPHABETIC" {
        modifiers = Shift+Lock;
        map[Shift] = Level2;
        map[Lock] = Level2;
    };
    type "KEYPAD" {
        modifiers = Shift+Mod2;
        map[Shift] = Level2;
        map[Mod2] = Level2;
    };
    type "LETTER_ALTGR" {
        modifiers = Shift+Lock+Mod5;
        map[Shift] = Level2;
        map[Lock] = Level2;
        map[Mod5] = Level3;
        map[Shift+Mod5] = Level4;
    };
};
xkb_compatibility "test" {
};
xkb_symbols "test" {
    name[Group1] = "Latin";
    name[Group2] = "Greek";
    key <AE01> { type = "TWO_LEVEL", symbols[Group1] = [ 1, exclam ] };
    key <AD01> {
        type[Group1] = "ALPHABETIC", symbols[Group1] = [ q, Q ],
        type[Group2] = "TWO_LEVEL", symbols[Group2] = [ semicolon, colon ]
    };
    key <AD02> {
        type[Group1] = "ALPHABETIC", symbols[Group1] = [ w, W ],
        type[Group2] = "ALPHABETIC", symbols[Group2] = [ Greek_finalsmallsigma, Greek_SIGMA ]
    };
    key <AD03> {
        type[Group1] = "LETTER_ALTGR", symbols[Group1] = [ e, E, EuroSign, EuroSign ],
        type[Group2] = "ALPHABETIC", symbols[Group2] = [ Greek_epsilon, Greek_EPSILON ]
    };
    key <AC01> {
        type[Group1] = "ALPHABETIC", symbols[Group1] = [ a, A ],
        type[Group2] = "ALPHABETIC", symbols[Group2] = [ Greek_alpha, Greek_ALPHA ]
    };
    key <AB03> {
        type[Group1] = "ALPHABETIC", symbols[Group1] = [ c, C ],
        type[Group2] = "ALPHABETIC", symbols[Group2] = [ Greek_psi, Greek_PSI ]
    };
    key <LFSH> { type = "ONE_LEVEL", repeat = No, symbols[Group1] = [ Shift_L ] };
    key <KP0> { type = "KEYPAD", symbols[Group1] = [ KP_Insert, KP_0 ] };
};
};
"#;

/// The real masks of `xkbcommon/xkbcommon-names.h`'s modifiers, in this keymap.
const SHIFT: u32 = 1;
const LOCK: u32 = 1 << 1;
const CONTROL: u32 = 1 << 2;
const MOD1: u32 = 1 << 3;
const MOD2: u32 = 1 << 4;
const MOD5: u32 = 1 << 7;

const CODE_1: u32 = 2;
const CODE_Q: u32 = 16;
const CODE_E: u32 = 18;
const CODE_A: u32 = 30;
const CODE_SHIFT: u32 = 42;
const CODE_C: u32 = 46;
const CODE_KP_0: u32 = 82;

fn xkb() -> Xkb {
    Xkb::open().expect("libxkbcommon is installed")
}

/// The test keymap's layout, with `depressed` held, `locked` locked and the layout `group`.
fn layout_with(depressed: u32, locked: u32, group: u32) -> impl KeyLayout {
    let mut layout = xkb()
        .layout(KEYMAP.as_bytes())
        .expect("the test keymap parses");
    layout.set_modifiers(ModifierMasks {
        depressed,
        latched: 0,
        locked,
        group,
    });
    layout
}

fn key(layout: &impl KeyLayout, code: u32) -> PressedKey {
    layout.key(code).expect("the keymap has the key")
}

/// What a key is: its character, the character with nothing held, and whether Shift chose it.
fn read(layout: &impl KeyLayout, code: u32) -> (Option<char>, Option<char>, bool) {
    let pressed = key(layout, code);
    (pressed.character, pressed.base, pressed.shift_used)
}

#[test]
fn shift_and_caps_lock_give_capitals() {
    let plain = layout_with(0, 0, 0);
    assert_eq!(read(&plain, CODE_A), (Some('a'), Some('a'), false));
    assert_eq!(plain.modifiers(), Modifiers::default());
    let shift = layout_with(SHIFT, 0, 0);
    assert_eq!(read(&shift, CODE_A), (Some('A'), Some('a'), true));
    assert_eq!(read(&shift, CODE_1), (Some('!'), Some('1'), true));
    assert!(shift.modifiers().shift);
    let caps = layout_with(0, LOCK, 0);
    assert_eq!(read(&caps, CODE_A), (Some('A'), Some('a'), false));
    assert_eq!(
        caps.modifiers(),
        Modifiers::default(),
        "Caps Lock is no modifier"
    );
}

#[test]
fn ctrl_shift_and_a_letter_keep_the_letter() {
    let layout = layout_with(CONTROL | SHIFT, 0, 0);
    assert_eq!(read(&layout, CODE_C), (Some('C'), Some('c'), true));
    let mods = layout.modifiers();
    assert!(mods.ctrl && mods.shift && !mods.alt && !mods.meta);
    assert!(layout_with(MOD1, 0, 0).modifiers().alt);
}

#[test]
fn num_lock_and_shift_choose_the_keypad_keysym() {
    for (depressed, locked, symbol, shift_used) in [
        (0, 0, KP_INSERT, false),
        (0, MOD2, KP_0, false),
        (SHIFT, MOD2, KP_INSERT, true),
        (SHIFT, 0, KP_0, true),
    ] {
        let pressed = key(&layout_with(depressed, locked, 0), CODE_KP_0);
        assert_eq!(pressed.symbol, symbol, "{depressed} {locked}");
        assert_eq!(pressed.shift_used, shift_used, "{depressed} {locked}");
    }
}

#[test]
fn alt_gr_makes_text_with_no_modifier() {
    let layout = layout_with(MOD5, 0, 0);
    assert_eq!(read(&layout, CODE_E), (Some('€'), Some('e'), false));
    assert_eq!(layout.modifiers(), Modifiers::default());
}

#[test]
fn the_second_layout_is_not_latin() {
    let latin = layout_with(0, 0, 0);
    assert!(key(&latin, CODE_Q).latin);
    let mut greek = layout_with(0, 0, 1);
    let q = key(&greek, CODE_Q);
    assert_eq!((q.character, q.latin), (Some(';'), false));
    assert_eq!(key(&greek, CODE_A).character, Some('α'));
    // Back to the first layout, decided again.
    greek.set_modifiers(ModifierMasks::default());
    assert!(key(&greek, CODE_Q).latin);
}

#[test]
fn an_unknown_key_is_none() {
    let layout = layout_with(0, 0, 0);
    for code in [0, 3, 9_999, u32::MAX - 8, u32::MAX] {
        assert!(layout.key(code).is_none(), "{code}");
    }
}

#[test]
fn a_modifier_key_does_not_repeat() {
    let layout = layout_with(0, 0, 0);
    assert!(!key(&layout, CODE_SHIFT).repeats);
    assert_eq!(key(&layout, CODE_SHIFT).symbol, SHIFT_L);
    assert!(key(&layout, CODE_A).repeats);
}

#[test]
fn a_bad_keymap_is_refused() {
    let xkb = xkb();
    for text in [&b"xkb_keymap { nonsense"[..], b"", b"\0", &[0xFF; 64]] {
        assert!(xkb.layout(text).is_none());
    }
}

/// The keymap of a program that types: its characters on the keys from the evdev code 1 on, as a
/// compositor writes it out.
fn typed_keymap(symbols: &[&str]) -> String {
    let keys = |line: fn(usize, &str) -> String| -> String {
        let numbered = symbols.iter().enumerate();
        numbered
            .map(|(place, symbol)| line(place, symbol))
            .collect()
    };
    let codes = keys(|place, _| format!("<K{place}> = {};\n", place + 9));
    let symbols = keys(|place, symbol| format!("key <K{place}> {{ [ {symbol} ] }};\n"));
    format!(
        "xkb_keymap {{\nxkb_keycodes \"typed\" {{\nminimum = 8;\nmaximum = 255;\n{codes}}};\n\
         xkb_types \"typed\" {{\ntype \"ONE_LEVEL\" {{ modifiers = none; }};\n}};\n\
         xkb_compatibility \"typed\" {{\n}};\n\
         xkb_symbols \"typed\" {{\n{symbols}}};\n}};\n"
    )
}

#[test]
fn a_typing_programs_keymaps_are_read() {
    let xkb = xkb();
    let read = |symbols: &[&str]| -> String {
        let layout = xkb.layout(typed_keymap(symbols).as_bytes());
        let layout = layout.expect("the keymap parses");
        (1..)
            .zip(symbols)
            .filter_map(|(code, _)| key(&layout, code).character)
            .collect()
    };
    assert_eq!(read(&["p", "U00E4", "U1F600"]), "p\u{e4}\u{1f600}");
    assert_eq!(
        read(&["minus", "7", "U20AC"]),
        "-7\u{20ac}",
        "the same keys"
    );
}

#[test]
fn a_utf8_locale_composes_a_dead_key() {
    let xkb = xkb();
    let mut compose = xkb
        .compose_in(c"en_US.UTF-8")
        .expect("X11's Compose files are installed");
    assert_eq!(compose.feed(SHIFT_L), Fed::Ignored);
    assert_eq!(compose.feed(DEAD_ACUTE), Fed::Waiting);
    assert_eq!(compose.feed(u32::from('e')), Fed::Composed);
    let mut text = [0; 8];
    let len = compose.text(&mut text);
    assert_eq!(&text[..len], "é".as_bytes());
    assert_eq!(compose.feed(DEAD_ACUTE), Fed::Waiting);
    assert_eq!(compose.feed(u32::from('x')), Fed::Cancelled);
    compose.feed(DEAD_ACUTE);
    compose.reset();
    assert_eq!(
        compose.feed(u32::from('e')),
        Fed::Nothing,
        "the reset forgot it"
    );
}
