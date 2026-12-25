//! The gallery started on a page of its own ([`LabStart::List`], [`LabStart::Text`],
//! [`LabStart::Fields`]): the start the lab keys `open=list`, `open=text` and `open=fields` give.
//! In the tab form the page is where a tap opens it, and in the sidebar form its row is selected.

use framebind_core::{App, BackEvent, Density};
use framebind_test::heap;

use super::{holding, tree};
use crate::tab_form::Tab;
use crate::tests::{FRAME_NS, H, SAFE, W, app_on, navigator_depth, painter, settle_app};
use crate::{LabStart, Page, probe};

/// Each start, its page, and the tab and the navigator depth it has in the tab form.
const STARTS: [(LabStart, Page, Tab, usize); 3] = [
    (LabStart::List, Page::List, Tab::Pages, 2),
    (LabStart::Text, Page::Text, Tab::Pages, 2),
    (LabStart::Fields, Page::Fields, Tab::Fields, 1),
];

/// A text each page shows and no other start does.
fn mark(page: Page) -> &'static str {
    match page {
        Page::List => "Row 1",
        Page::Text => "The quick brown fox jumps over the lazy dog.",
        _ => "Email",
    }
}

/// The gallery on `start` at rest, in `density`, and its clock.
fn opened(start: LabStart, density: Density) -> (App, i64) {
    let mut app = app_on(|| start.root(), painter(), W, H, SAFE);
    app.set_density(density);
    let mut now = 0;
    settle_app(&mut app, &mut now);
    (app, now)
}

/// The shown tab and the depth of its navigator.
fn place(app: &mut App) -> (Tab, usize) {
    let g = probe().expect("the shell is built");
    let tab = app.update(|| g.navigation.tab());
    (tab, navigator_depth(app, g.nav))
}

#[test]
fn page_start_opens_page_in_tab_form() {
    for (start, page, tab, depth) in STARTS {
        let (mut app, _) = opened(start, Density::Touch);
        assert_eq!(place(&mut app), (tab, depth), "{start:?}");
        let u = tree(&mut app);
        assert!(!holding(&u, mark(page)).is_empty(), "{start:?}");
    }
}

#[test]
fn page_start_selects_row_in_sidebar_form() {
    for (start, page, ..) in STARTS {
        let (mut app, _) = opened(start, Density::Compact);
        let g = probe().expect("the shell is built");
        let selected = app.update(|| g.navigation.selected.get_untracked());
        assert_eq!(selected, page.index() + 1, "{start:?}");
        let u = tree(&mut app);
        assert!(!holding(&u, mark(page)).is_empty(), "{start:?}");
    }
}

#[test]
fn back_from_a_started_page_stays_back() {
    // The page is pushed once: Back shows the Pages list, and the tab opened again shows it too.
    let (mut app, mut now) = opened(LabStart::List, Density::Touch);
    assert!(app.back(BackEvent::Invoked));
    settle_app(&mut app, &mut now);
    assert_eq!(place(&mut app), (Tab::Pages, 1));
    let g = probe().expect("the shell is built");
    for tab in [Tab::Home, Tab::Pages] {
        app.update(|| g.navigation.show_tab(tab));
        settle_app(&mut app, &mut now);
        assert_eq!(place(&mut app), (tab, 1));
    }
}

#[test]
fn a_started_page_idles_at_rest() {
    for (start, ..) in STARTS {
        let (mut app, mut now) = opened(start, Density::Touch);
        assert_eq!(app.next_deadline_ns(), None, "{start:?}: no timer");
        for vsync in 0..60 {
            now += FRAME_NS;
            let (frame, ops) = heap::count(|| app.frame(now));
            assert!(frame.is_none(), "{start:?}: a frame in vsync {vsync}");
            assert_eq!(ops, 0, "{start:?}: heap operations in vsync {vsync}");
        }
    }
}
