use accesskit::Role;
use framebind_core::BackEvent;
use framebind_widgets::icons;

use super::accessibility::{one, tree};
use super::{FRAME_NS, Phone, node_box, phone};
use crate::Page;

mod data;
mod grid;
mod mixed;
mod refresh;
mod sections;

/// The titles of the list items, and the size of the list that holds `list`.
fn list_items(p: &mut Phone, list: &str) -> (Vec<String>, Option<usize>) {
    let u = tree(&mut p.app);
    let titles = u
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::ListItem)
        .filter_map(|(_, n)| n.label().map(str::to_owned))
        .collect();
    let id = one(&u, Role::List, list);
    let (_, node) = u.nodes.iter().find(|(i, _)| *i == id).expect("the list");
    (titles, node.size_of_set())
}

#[test]
fn lists_page_is_after_list_on_home() {
    assert_eq!(Page::ALL.len(), 12);
    assert_eq!(&Page::ALL[..2], &[Page::List, Page::Lists]);
    assert_eq!(Page::Lists.title(), "Lists");
    assert_eq!(Page::Lists.subtitle(), "Mixed rows, grids, sections");
    assert_eq!(Page::Lists.icon().name, icons::LAYOUT_GRID.name);
    assert_eq!(Page::Lists.count(), None);

    // Rows below the fold are in the tree only once Home scrolls to them.
    let mut p = phone();
    p.show_page_row("Lists");
    let (titles, size) = list_items(&mut p, "Pages");
    let list = titles.iter().position(|t| t == "List").expect("List row");
    assert_eq!(titles[list + 1], "Lists", "{titles:?}");
    assert_eq!(size, Some(12), "a list of twelve");
}

#[test]
fn lists_page_opens_with_its_bar() {
    let mut p = phone();
    p.open(Page::Lists.index());
    assert_eq!(p.depth(), 2, "pushed");

    let u = tree(&mut p.app);
    one(&u, Role::Heading, "Lists");
    let (titles, rows) = list_items(&mut p, "Screens");
    assert_eq!(
        titles,
        ["Mixed heights", "Pull to refresh", "Grid", "Sections"]
    );
    assert_eq!(rows, Some(4));

    p.now += FRAME_NS;
    assert!(p.app.frame(p.now).is_none(), "a frame at rest");

    let back = node_box(&mut p, Role::Button, "Back");
    p.tap(back);
    p.settle();
    assert_eq!(p.depth(), 1, "popped by its Back button");

    p.open(Page::Lists.index());
    assert!(p.app.back(BackEvent::Invoked), "a system back pops it");
    p.settle();
    assert_eq!(p.depth(), 1);
}
