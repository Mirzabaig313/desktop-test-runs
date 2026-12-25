//! The Desktop page: its cards, each a group named by its title, the first holding the existing
//! widgets the desktop tasks check; one tree for both looks and both layouts; and its row as the
//! last of the pages.

use accesskit::{Role, TreeUpdate};
use framebind_widgets::{SOFT, icons, set_look};

use super::accessibility::{one, tree};
use super::glass_pages::{press, set_layout};
use super::home_page::filled_with;
use super::{SAFE, W, painter, phone, phone_with};
use crate::build_counts::{Tree, count};
use crate::plugins::PLUGIN_COUNT;
use crate::{Layout, Page, desktop, home};

/// A screen tall enough that the whole page, every card, is in the accessibility tree.
const TALL_PX: u32 = 9000;

#[test]
fn desktop_page_lists_its_cards() {
    let mut p = phone_with(painter(), W, TALL_PX, SAFE);
    p.open(Page::Desktop.index());
    assert_eq!(p.depth(), 2, "the Desktop row opens its page");
    let u = tree(&mut p.app);
    one(&u, Role::Heading, "Desktop");
    assert!(!desktop::CARDS.is_empty(), "the page has a card");
    assert_eq!(
        desktop::CARDS[0].title,
        "Existing widgets",
        "the first card"
    );
    // A section is a group, which AccessKit names a generic container with a label.
    for card in desktop::CARDS {
        one(&u, Role::GenericContainer, card.title);
    }
    // The first card's widgets, where the desktop tasks' checks look: a list with rows, chips,
    // a slider and a field.
    let roles = |role: Role| u.nodes.iter().filter(|(_, n)| n.role() == role).count();
    assert_eq!(roles(Role::ListItem), 4, "a list with its four rows");
    one(&u, Role::Slider, "Volume");
    one(&u, Role::TextInput, "Note title");
    for chip in desktop::existing::CHIPS {
        one(&u, Role::Button, chip);
    }
}

#[test]
fn the_expanders_card_says_which_are_open() {
    let mut p = phone_with(painter(), W, TALL_PX, SAFE);
    p.open(Page::Desktop.index());
    let u = tree(&mut p.app);
    assert_eq!(expanded(&u, "Details"), Some(false), "closed at start");
    assert_eq!(expanded(&u, "Shortcuts"), Some(true), "open at start");
    assert_eq!(reads(&u, "Details closed, Shortcuts open"), 1, "the line");
    assert_eq!(reads(&u, "Created on 12 December"), 0, "a closed body");
    press(&mut p, Role::Button, "Details");
    let u = tree(&mut p.app);
    assert_eq!(expanded(&u, "Details"), Some(true), "a click opens it");
    assert_eq!(
        reads(&u, "Details open, Shortcuts open"),
        1,
        "the line follows"
    );
    assert_eq!(reads(&u, "Created on 12 December"), 1, "the body shows");
}

/// Whether the expander named `name` is open, as its node says.
fn expanded(u: &TreeUpdate, name: &str) -> Option<bool> {
    let id = one(u, Role::Button, name);
    let (_, node) = u.nodes.iter().find(|(i, _)| *i == id).expect("the node");
    node.is_expanded()
}

/// How many texts read `line`: a text's words are its node's value.
fn reads(u: &TreeUpdate, line: &str) -> usize {
    u.nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Label && n.value() == Some(line))
        .count()
}

#[test]
fn desktop_page_builds_once_across_looks() {
    let mut p = phone();
    p.open(Page::Desktop.index());
    assert_eq!(count(Tree::Desktop), 1, "built once when opened");
    p.app
        .update(|| set_look(filled_with(framebind_core::Rgba(200, 40, 40, 255))));
    p.settle();
    p.app.update(|| set_look(SOFT));
    p.settle();
    assert_eq!(count(Tree::Desktop), 1, "a look switch builds nothing");
    set_layout(&mut p, Layout::Glass);
    set_layout(&mut p, Layout::Soft);
    assert_eq!(count(Tree::Desktop), 1, "one tree serves both layouts");
    assert_eq!(p.depth(), 2, "the page stays open");
    one(&tree(&mut p.app), Role::Heading, "Desktop");
}

#[test]
fn desktop_is_the_eleventh_page() {
    assert_eq!(Page::ALL.len(), 12);
    assert_eq!(Page::ALL[10], Page::Desktop, "before Images, the last page");
    assert_eq!(Page::Desktop.title(), "Desktop");
    assert_eq!(Page::Desktop.subtitle(), "Menus, tooltips, shortcuts");
    assert_eq!(Page::Desktop.icon().name, icons::MENU.name);
    assert_eq!(Page::Desktop.count(), None);
    assert_eq!(
        home::subtitle_line(),
        format!("12 pages and {PLUGIN_COUNT} plugins")
    );
}
