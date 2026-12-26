//! The Sections screen: 10,000 rows under hour headers that stick.

use accesskit::Role;
use framebind_core::{BackEvent, testing};

use super::super::accessibility::{one, tree};
use super::super::{FRAME_NS, Phone, node_box, phone};
use crate::Page;
use crate::lists::data::{is_section_header, section_count, section_entry_count};

/// The row of the Lists page, and the bar's title of the screen it opens.
const LABEL: &str = "Sections";

fn sections_phone() -> Phone {
    let mut p = phone();
    p.open(Page::Lists.index());
    let row = node_box(&mut p, Role::ListItem, LABEL);
    p.tap(row);
    p.settle();
    p
}

/// The list's box in px: `[x, y, w, h]`.
fn list_box(p: &mut Phone) -> [f32; 4] {
    let u = tree(&mut p.app);
    let size = Some(section_entry_count() as usize);
    let list = u
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::List && n.size_of_set() == size);
    let b = list.expect("the list").1.bounds().expect("a box");
    let s = f64::from(p.scale);
    [b.x0, b.y0, b.width(), b.height()].map(|v| (v * s) as f32)
}

/// The place of the first entry that shows, and how many headers are at or above it.
fn first_shown(p: &mut Phone) -> (usize, usize) {
    let u = tree(&mut p.app);
    let first = u
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::ListItem)
        .find_map(|(_, n)| n.position_in_set())
        .expect("an entry shows");
    let headers = (0..=first as u32).filter(|&i| is_section_header(i));
    (first, headers.count())
}

/// A flick up over the list, settled.
fn fling(p: &mut Phone) {
    let [x, y, w, h] = list_box(p);
    let x = x + w / 2.0;
    p.drag((x, y + h * 0.8), (x, y + h * 0.2), 6, 8);
    p.settle();
}

/// Whether the last frame painted a box as wide as the list at its top, over its rows.
fn header_at_top(p: &mut Phone) -> bool {
    let [_, y, w, _] = list_box(p);
    p.app.repaint_all();
    let scene = p.settle();
    let quads = testing::instances(&scene).quads;
    let tall = |h: f32| h >= 31.0 * p.scale && h <= 40.0 * p.scale;
    quads
        .iter()
        .any(|q| (q.bounds[1] - y).abs() < 1.0 && q.bounds[2] >= w - 1.0 && tall(q.bounds[3]))
}

#[test]
fn sections_screen_pins_the_hour_headers() {
    let mut p = sections_phone();
    assert_eq!(p.depth(), 3, "pushed over the Lists page");
    let u = tree(&mut p.app);
    one(&u, Role::Heading, LABEL);
    let hours = u
        .nodes
        .iter()
        .filter(|(_, n)| n.label().is_some_and(|l| l.starts_with("Today, ")));
    assert!(hours.count() >= 1, "the first hour's header is told");
    let [x, y, w, h] = list_box(&mut p);
    let x = x + w / 2.0;
    // A slow drag that ends inside the first hour, past its header.
    p.drag((x, y + h * 0.6), (x, y + h * 0.6 - 130.0 * p.scale), 20, 16);
    p.settle();
    let (first, _) = first_shown(&mut p);
    assert!(first > 0 && !is_section_header(first as u32), "{first}");
    assert!(header_at_top(&mut p), "the hour's header is over the rows");
    // At rest, and Back pops it.
    p.now += FRAME_NS;
    assert!(p.app.frame(p.now).is_none(), "a frame at rest");
    assert_eq!(p.app.next_deadline_ns(), None);
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    assert_eq!(p.depth(), 2);
}

#[test]
fn ten_list_flings_cross_several_headers() {
    let mut p = sections_phone();
    let (_, mut before) = first_shown(&mut p);
    for n in 0..10 {
        fling(&mut p);
        let (first, now) = first_shown(&mut p);
        assert!(now >= before + 2, "fling {n}: {before} to {now}");
        assert!(header_at_top(&mut p) || is_section_header(first as u32));
        before = now;
    }
    assert!(before < section_count() as usize);
}
