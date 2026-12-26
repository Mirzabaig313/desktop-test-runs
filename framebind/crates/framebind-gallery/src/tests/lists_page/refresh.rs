//! The Pull to refresh screen: a pull at the top of its list, the button and the accessibility
//! action each start a refresh of 1.5 s, and the line above the list counts the ones that ended.

use accesskit::Role;
use framebind_core::PointerPhase;

use super::super::accessibility::{one, tree};
use super::super::{FRAME_NS, Phone, node_box, phone};
use crate::Page;
use crate::lists::refresh::REFRESH_DEMO_MS;

/// The row of the Lists page, and the bar's title of the screen it opens.
const LABEL: &str = "Pull to refresh";

/// A phone on the screen, settled.
fn refresh_phone() -> Phone {
    let mut p = phone();
    p.open(Page::Lists.index());
    let row = node_box(&mut p, Role::ListItem, LABEL);
    p.tap(row);
    p.settle();
    p
}

/// Whether a text says that `n` refreshes ended.
fn counts(p: &mut Phone, n: u32) -> bool {
    let words = format!("Refreshed {n} times");
    let u = tree(&mut p.app);
    u.nodes.iter().any(|(_, n)| n.value() == Some(&*words))
}

/// Whether the indicator turns.
fn turns(p: &mut Phone) -> bool {
    let u = tree(&mut p.app);
    u.nodes
        .iter()
        .any(|(_, n)| n.role() == Role::ProgressIndicator && n.label() == Some("Refresh"))
}

/// Draws frames for `ms` ms.
fn run(p: &mut Phone, ms: u32) {
    let end = p.now + i64::from(ms) * 1_000_000;
    while p.now < end {
        p.frame();
    }
}

/// A drag down at the list's top by `px` px, held still, then lifted.
fn pull(p: &mut Phone, px: f32) {
    let u = tree(&mut p.app);
    let list = u.nodes.iter().find(|(_, n)| n.role() == Role::List);
    let r = list.and_then(|(_, n)| n.bounds()).expect("the list");
    let s = f64::from(p.scale);
    let (x, y) = (((r.x0 + r.x1) / 2.0 * s) as f32, (r.y0 * s) as f32 + 40.0);
    p.touch(PointerPhase::Down, x, y, 1);
    for step in 1..=10_u8 {
        p.touch(PointerPhase::Move, x, y + px * f32::from(step) / 10.0, 8);
        p.frame();
    }
    run(p, 200);
    p.touch(PointerPhase::Up, x, y + px, 1);
}

#[test]
fn refresh_screen_counts_finished_refreshes() {
    let mut p = refresh_phone();
    one(&tree(&mut p.app), Role::Heading, LABEL);
    assert!(counts(&mut p, 0));

    let far = 260.0 * p.scale;
    pull(&mut p, far);
    p.frame();
    assert!(turns(&mut p) && counts(&mut p, 0), "it runs");
    // A pull while it runs starts no other.
    pull(&mut p, far);
    run(&mut p, REFRESH_DEMO_MS);
    assert!(counts(&mut p, 1));
    p.settle();
    assert!(!turns(&mut p));

    // A short pull refreshes nothing; the button does.
    let short = 100.0 * p.scale;
    pull(&mut p, short);
    p.frame();
    assert!(!turns(&mut p));
    let now = node_box(&mut p, Role::Button, "Refresh now");
    p.tap(now);
    p.frame();
    assert!(turns(&mut p));
    run(&mut p, REFRESH_DEMO_MS + 100);
    p.settle();
    assert!(counts(&mut p, 2) && !turns(&mut p));
}

#[test]
fn refresh_screen_at_rest_wants_no_frame() {
    let mut p = refresh_phone();
    let far = 260.0 * p.scale;
    for pulled in [false, true] {
        if pulled {
            pull(&mut p, far);
            run(&mut p, REFRESH_DEMO_MS + 100);
            p.settle();
        }
        p.now += FRAME_NS;
        assert!(p.app.frame(p.now).is_none(), "pulled: {pulled}");
        assert_eq!(p.app.next_deadline_ns(), None, "pulled: {pulled}");
    }
}
