//! A field's menu by keyboard: the context-menu key opens it with its first item highlighted, the
//! arrows move the highlight, Return and Space choose, Escape and Tab close, and the field keeps
//! the focus and its selection.

use framebind_core::{
    BuildCx, EditBuffer, ImeEdit, Key, KeyEvent, Modifiers, PlatformRequest, PointerButton,
    PointerEvent, PointerKind, PointerPhase, Rgba, View,
};

use super::{Harness, MS, SCALE, at, copies, fill, gap, harness};
use crate::tests::contrast;
use crate::{DEFAULT_LOOK, Look, SOFT, button, column, secret_field, set_look, text_field};

const TEXT: &str = "hello brave world";
const MIDDLE: f32 = 24.0;

const ALL: [&str; 4] = ["Cut", "Copy", "Paste", "Select all"];

impl Harness {
    fn key(&mut self, key: Key) -> bool {
        self.key_with(key, Modifiers::default())
    }

    fn key_with(&mut self, key: Key, mods: Modifiers) -> bool {
        let taken = self.app.key_event(KeyEvent::new(key, mods));
        self.frames(2);
        taken
    }

    /// What was said to a screen reader since the last call.
    fn said(&mut self) -> Vec<String> {
        let tree = self.app.accessibility_tree();
        let said = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.live().is_some())
            .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned))
            .collect();
        // Past the time a text is kept for, it leaves with the next trees.
        for _ in 0..3 {
            self.now += 4_000;
            self.frames(2);
            self.app.take_accessibility_change();
            drop(self.app.accessibility_tree());
        }
        said
    }

    /// Which item has the highlight, by the border drawn in it.
    fn highlighted(&mut self) -> Option<&'static str> {
        let rings = self.highlight_boxes();
        assert!(rings.len() <= 1, "one highlight: {rings:?}");
        let &[x, y, w, h] = rings.first()?;
        let menu = self.menu();
        menu.into_iter()
            .find(|&(_, (mx, my))| x <= mx && mx <= x + w && y <= my && my <= y + h)
            .map(|(label, _)| label)
    }

    /// The boxes of the items drawn with a border in the focus colour, in dp.
    fn highlight_boxes(&mut self) -> Vec<[f32; 4]> {
        let focus = super::to_linear_premul(crate::default_theme(false).colors.focus);
        let menu = self.menu_box_of();
        let scene = self.scene();
        super::testing::instances(&scene.scene)
            .quads
            .iter()
            .filter(|q| q.border == focus)
            .map(|q| q.bounds.map(|v| v / SCALE))
            .filter(|b| {
                menu.is_some_and(|m| {
                    b[0] >= m[0] - 0.5
                        && b[1] >= m[1] - 0.5
                        && b[0] + b[2] <= m[0] + m[2] + 0.5
                        && b[1] + b[3] <= m[1] + m[3] + 0.5
                })
            })
            .collect()
    }

    /// The menu's box, or `None` while it is hidden.
    fn menu_box_of(&mut self) -> Option<[f32; 4]> {
        (!self.labels().is_empty()).then(|| self.menu_box())
    }
}

/// A field over [`TEXT`] below 300 dp of room, focused, with "brave" selected and its menu opened
/// by the key.
fn opened() -> Harness {
    let mut h = harness(800.0, EditBuffer::new(TEXT), |b| {
        column((gap(300.0), text_field(b), button("After").on_tap(|| {})))
    });
    h.app.set_accessibility_active(true);
    h.tap(at(TEXT, 8), 324.0, 100);
    assert!(h.app.ime_edit(ImeEdit::SetSelection { start: 6, end: 11 }));
    h.frames(2);
    h.said();
    assert!(h.key(Key::ContextMenu));
    h
}

#[test]
fn the_first_item_is_highlighted_and_said() {
    let mut h = opened();
    assert_eq!(h.labels(), ALL);
    assert_eq!(h.highlighted(), Some("Cut"));
    assert_eq!(h.said(), ["Cut, 1 of 4"]);
}

#[test]
fn the_arrows_move_the_highlight_and_stop_at_the_ends() {
    let mut h = opened();
    let field = h.focused();
    for (key, item) in [
        (Key::Up, "Cut"),
        (Key::Down, "Copy"),
        (Key::Right, "Paste"),
        (Key::Left, "Copy"),
        (Key::End, "Select all"),
        (Key::Down, "Select all"),
        (Key::Home, "Cut"),
    ] {
        assert!(h.key(key), "{key:?}");
        assert_eq!(h.highlighted(), Some(item), "{key:?}");
    }
    assert_eq!(h.selection(), 6..11, "the field's selection stays");
    assert_eq!(h.focused(), field, "and its focus");
}

#[test]
fn each_highlighted_item_is_said_once() {
    let mut h = opened();
    h.said();
    h.key(Key::Down);
    assert_eq!(h.said(), ["Copy, 2 of 4"]);
    h.key(Key::End);
    assert_eq!(h.said(), ["Select all, 4 of 4"]);
    h.key(Key::End);
    assert_eq!(h.said(), Vec::<String>::new(), "it did not move");
}

#[test]
fn return_and_space_choose_the_item() {
    for choose in [Key::Enter, Key::Char(' ')] {
        let mut h = opened();
        let field = h.focused();
        h.key(Key::Down);
        h.app.take_requests();
        assert!(h.key(choose));
        assert_eq!(
            copies(&h.app.take_requests()),
            [("brave".to_owned(), false)],
            "{choose:?} copies"
        );
        assert_eq!(h.labels(), Vec::<&str>::new(), "and closes the menu");
        assert_eq!(h.text(), TEXT, "nothing was typed");
        assert_eq!(h.focused(), field);
    }
}

#[test]
fn a_held_return_chooses_nothing() {
    let mut h = opened();
    h.app.take_requests();
    let held = KeyEvent::new(Key::Enter, Modifiers::default()).with_repeat(true);
    assert!(h.app.key_event(held), "taken");
    h.frames(2);
    assert_eq!(h.labels(), ALL, "the menu stays");
}

#[test]
fn escape_closes_the_menu_only() {
    let mut h = opened();
    let field = h.focused();
    assert!(h.key(Key::Escape));
    assert_eq!(h.labels(), Vec::<&str>::new());
    assert_eq!(h.selection(), 6..11);
    assert_eq!(h.focused(), field);
    assert!(!h.key(Key::Escape), "the next one is not the menu's");
}

#[test]
fn escape_closes_a_menu_the_pointer_opened() {
    let mut h = harness(800.0, EditBuffer::new(TEXT), text_field);
    h.now += 400;
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        let e = PointerEvent::touch(phase, 0, at(TEXT, 8) * SCALE, MIDDLE * SCALE, h.now * MS);
        h.app.pointer(
            e.with_kind(PointerKind::Mouse)
                .with_button(PointerButton::Secondary),
        );
    }
    h.frames(2);
    assert_eq!(h.labels(), ALL);
    assert_eq!(h.highlighted(), None, "the pointer chooses");
    assert!(h.key(Key::Escape));
    assert_eq!(h.labels(), Vec::<&str>::new());
    assert_eq!(h.selection(), 6..11);
}

#[test]
fn the_pointers_menu_leaves_the_arrows_to_the_field() {
    let mut h = harness(800.0, EditBuffer::new(TEXT), text_field);
    h.hold(at(TEXT, 8), MIDDLE, 100);
    h.lift(at(TEXT, 8), MIDDLE);
    assert_eq!(h.labels(), ALL);
    h.key(Key::Left);
    assert_eq!(h.selection(), 6..6, "the caret moves");
}

#[test]
fn tab_closes_the_menu_and_moves_on() {
    let mut h = opened();
    let field = h.focused();
    assert!(h.key(Key::Tab));
    assert_eq!(h.labels(), Vec::<&str>::new());
    assert!(h.focused().is_some() && h.focused() != field);
}

#[test]
fn typing_closes_the_menu_and_types() {
    let mut h = opened();
    assert!(h.key(Key::Char('x')));
    assert_eq!(h.labels(), Vec::<&str>::new());
    assert_eq!(h.text(), "hello x world");
}

#[test]
fn the_highlight_follows_fewer_items() {
    let mut h = opened();
    h.key(Key::End);
    // Select all leaves the menu's last item out while the menu stays.
    h.key_with(
        Key::Char('a'),
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    );
    assert_eq!(h.labels(), ["Cut", "Copy", "Paste"]);
    assert_eq!(h.highlighted(), Some("Paste"));
    h.app.take_requests();
    h.key(Key::Enter);
    assert!(h.app.take_requests().contains(&PlatformRequest::Paste));
}

#[test]
fn a_masked_secrets_menu_says_only_its_items() {
    let mut h = harness(400.0, EditBuffer::new_secret(), secret_field);
    h.app.set_accessibility_active(true);
    fill(&mut h, "one two");
    h.tap(60.0, MIDDLE, 100);
    h.said();
    assert!(h.key(Key::ContextMenu));
    assert_eq!(h.said(), ["Paste, 1 of 2"]);
    h.key(Key::Escape);
    assert_eq!(h.labels(), Vec::<&str>::new());
}

#[test]
fn the_menus_keys_are_free_at_rest() {
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    assert!(!h.app.menu_keys_wanted());
    h.tap(at(TEXT, 8), MIDDLE, 100);
    assert!(!h.app.menu_keys_wanted(), "no menu shows");
    assert!(h.key(Key::ContextMenu));
    assert!(h.app.menu_keys_wanted());
    h.key(Key::Escape);
    assert!(!h.app.menu_keys_wanted());
}

/// The sheet a menu is drawn on and the highlight's colour, in each built-in look and theme.
#[test]
fn the_highlight_stands_out_from_the_menu() {
    for (name, look) in [("default", DEFAULT_LOOK), ("soft", SOFT)] {
        for dark in [false, true] {
            let (focus, sheet) = highlight_colors(look, dark);
            let ratio = contrast(focus, sheet);
            assert!(ratio >= 3.0, "{name}, dark {dark}: {ratio}");
        }
    }
}

fn highlight_colors(look: Look, dark: bool) -> (Rgba, Rgba) {
    let out = std::rc::Rc::new(std::cell::Cell::new(None));
    let o = out.clone();
    let mut app = framebind_core::App::new(super::painter(), move || {
        move |cx: &mut BuildCx| {
            set_look(look);
            let source = crate::look::theme_source(cx);
            framebind_core::effect(move || {
                let theme = source.get();
                o.set(Some((
                    theme.colors.focus,
                    theme.materials.sheet.fill(&theme.colors),
                )));
            });
            gap(1.0).build(cx)
        }
    });
    app.set_system_dark(dark);
    out.get().expect("the theme was read")
}
