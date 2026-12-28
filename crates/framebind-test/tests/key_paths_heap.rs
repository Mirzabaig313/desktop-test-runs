//! Moving through a focus group costs what moving between plain elements costs, and a key that no
//! shortcut takes costs the same with and without a shortcut bound.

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

type Made = (Env, [ElementId; 9]);

struct Rows {
    app: TestApp,
    env: Env,
    /// One row, a group of three, one row, three plain rows, one row.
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

/// The window at rest. `bound` binds Control-Meta-S on the first row.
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
        let (_, ops) = count(|| self.app.app_mut().key_event(KeyEvent::new(key, mods)));
        ops
    }

    fn focus_on(&mut self, e: ElementId) {
        let env = self.env;
        self.app.update(|| env.focus.set(Some(e)));
    }

    /// The heap operations of Tab, Down and Tab, from `start`.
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
    // The first pass turns the key mode on and grows the lists that are kept.
    r.three_moves(before);
    r.three_moves(between);
    // Into, inside and out of the group, against three moves between plain rows.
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
        r.key(Key::Char('q'), CTRL_META);
        r.key(Key::Char('q'), CTRL_META);
    }
    // Keys that no shortcut takes, one with the bound key's modifiers and two with others.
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
