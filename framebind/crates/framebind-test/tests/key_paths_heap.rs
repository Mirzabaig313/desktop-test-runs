//! The heap operations of the key paths a focus group and a shortcut add (rule 11): a move into,
//! inside and out of a group costs what the same moves between plain elements cost, and a key
//! that no shortcut takes costs what it costs with no shortcut bound. The counting allocator is
//! this binary's global allocator, so it is its own test binary. `framebind-core` forbids
//! `unsafe` and cannot count, so these tests live here.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, Env, Key, KeyEvent, LayoutStyle, Modifiers, Role, Semantics,
};
use framebind_test::heap::{self, CountingAllocator, count};
use framebind_test::{TestApp, TestAppConfig};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};
const CTRL_META: Modifiers = Modifiers {
    shift: false,
    ctrl: true,
    alt: false,
    meta: true,
};

/// What the root hands out: the env and the nine rows.
type Made = (Env, [ElementId; 9]);

/// The elements of the window, top to bottom.
struct Rows {
    app: TestApp,
    env: Env,
    /// Before the group, its three members, between, the three plain rows, and the last.
    ids: [ElementId; 9],
}

fn row(cx: &mut BuildCx, selected: bool) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || LayoutStyle {
        width: Dimension::Dp(100.0),
        height: Dimension::Dp(30.0),
        ..LayoutStyle::default()
    });
    cx.on_tap(e, || {});
    cx.bind_semantics(e, move || Semantics {
        role: Role::Button,
        label: Some("Row".to_owned()),
        selected: Some(selected),
        ..Semantics::default()
    });
    e
}

/// A window with a tappable row, a group of three, a row, three plain rows and a row, drawn and
/// at rest. `bound` binds a Control-Meta-S shortcut on the first row.
fn rows(bound: bool) -> Rows {
    let made: Rc<Cell<Option<Made>>> = Rc::default();
    let out = Rc::clone(&made);
    let config = TestAppConfig {
        width_px: 400,
        height_px: 400,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let ids: [ElementId; 9] = std::array::from_fn(|i| row(cx, i == 1));
            let group = cx.element();
            cx.set_children(group, &ids[1..4]);
            cx.set_focus_group(group, true);
            let mut children = vec![ids[0], group];
            children.extend_from_slice(&ids[4..]);
            cx.set_children(root, &children);
            if bound {
                cx.on_shortcut(ids[0], Key::Char('s'), CTRL_META, || {});
            }
            out.set(Some((cx.env(), ids)));
            root
        }
    });
    assert!(heap::is_installed(), "the counting allocator counts");
    let (env, ids) = made.take().expect("built");
    Rows { app, env, ids }
}

impl Rows {
    fn key(&mut self, key: Key, mods: Modifiers) -> u64 {
        let (handled, ops) = count(|| self.app.app_mut().key_event(KeyEvent::new(key, mods)));
        let _ = handled;
        ops
    }

    fn focus_on(&mut self, e: ElementId) {
        let env = self.env;
        self.app.update(|| env.focus.set(Some(e)));
    }

    /// The heap operations of three moves: from `start`, Tab, Down and Tab again.
    fn three_moves(&mut self, start: ElementId) -> [u64; 3] {
        self.focus_on(start);
        let tab = self.key(Key::Tab, NONE);
        let down = self.key(Key::Down, NONE);
        let tab_again = self.key(Key::Tab, NONE);
        [tab, down, tab_again]
    }
}

#[test]
fn group_moves_cost_what_plain_moves_cost() {
    let mut r = rows(false);
    let [before, _, _, _, between, ..] = r.ids;
    // A warm-up pass makes the key mode and every list that grows grown already.
    r.three_moves(before);
    r.three_moves(between);
    // Into the group, inside it and out of it, against three moves between plain rows (the
    // same number of stops in the same window).
    let group = r.three_moves(before);
    let plain = r.three_moves(between);
    assert_eq!(group, plain, "a group move costs what a plain move costs");
}

#[test]
fn shortcut_lookup_adds_no_heap_operations() {
    let mut free = rows(false);
    let mut bound = rows(true);
    let first = free.ids[0];
    for r in [&mut free, &mut bound] {
        r.focus_on(first);
        // The key warms what a key press uses.
        r.key(Key::Char('q'), CTRL_META);
        r.key(Key::Char('q'), CTRL_META);
    }
    // A key no shortcut takes, with the bound key's own modifiers and with others.
    for (key, mods) in [
        (Key::Char('q'), CTRL_META),
        (Key::Char('s'), NONE),
        (
            Key::Char('s'),
            Modifiers {
                alt: true,
                ..CTRL_META
            },
        ),
    ] {
        let without = free.key(key, mods);
        let with = bound.key(key, mods);
        assert_eq!(with, without, "{key:?} with {mods:?} costs the same");
    }
}
