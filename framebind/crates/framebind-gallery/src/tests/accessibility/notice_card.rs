//! The Widgets page's notice card: an info notice and a danger notice with a button, each
//! message a polite live label, read once.

use accesskit::{Live, Role, TreeUpdate};

use super::widgets_page::{click, scroll_to_button, shows, widgets_page};
use super::{one, reading, summary, tree};

/// The words of the polite live labels in `u`.
fn live_lines(u: &TreeUpdate) -> Vec<String> {
    u.nodes
        .iter()
        .filter(|(_, n)| n.live() == Some(Live::Polite) && n.role() == Role::Label)
        .filter_map(|(_, n)| n.value().map(str::to_owned))
        .collect()
}

#[test]
fn the_notice_card_shows_both_tones() {
    let mut p = widgets_page();
    scroll_to_button(&mut p, "Try again");
    let u = tree(&mut p.app);
    let lines = live_lines(&u);
    for words in [
        "Notes sync when this phone is online.",
        "The server did not answer. Your notes stay on this phone.",
    ] {
        assert!(lines.contains(&words.to_owned()), "{:?}", summary(&u));
        assert_eq!(reading(&u, words).len(), 1, "read once: {words}");
    }
    one(&u, Role::Button, "Try again");
    click(&mut p, "Try again");
    let u = tree(&mut p.app);
    assert!(shows(&u, "button tapped: 1"), "{:?}", summary(&u));
    p.settle();
}
