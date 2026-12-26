//! The gallery started on a page of its own ([`LabStart::List`], [`LabStart::Text`],
//! [`LabStart::Fields`]): the start the lab keys `open=list`, `open=text` and `open=fields` give.
//! In the tab form the page is where a tap opens it, and in the sidebar form its row is selected.

use accesskit::Action;
use framebind_core::{App, BackEdge, BackEvent, Density, Key, KeyEvent, Modifiers};
use framebind_test::heap;

use super::{holding, scroller, tree};
use crate::tab_form::Tab;
use crate::tests::accessibility::act;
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

/// One Back at the app as Android's key path gives it: the start at the key's Down, then the end
/// at its Up. The app takes it, and says before and after each part that it takes the next one.
fn back_by_key(app: &mut App, at: &str) {
    assert!(app.can_go_back(), "{at}: before the start");
    assert!(
        app.back(BackEvent::Started {
            edge: BackEdge::None
        }),
        "{at}: the start"
    );
    assert!(app.can_go_back(), "{at}: between the start and the end");
    assert!(app.back(BackEvent::Invoked), "{at}: the end");
    assert!(
        app.can_go_back(),
        "{at}: the Pages root goes back to Home, with no gap before the next frame"
    );
}

#[test]
fn back_pops_a_started_page_at_every_frame() {
    // From before the first frame to well past the end of the push.
    for frames in 0..90 {
        let mut app = app_on(|| LabStart::List.root(), painter(), W, H, SAFE);
        let mut now = 0;
        for frame in 0..frames {
            now += FRAME_NS;
            app.frame(now);
            assert!(app.can_go_back(), "after frame {frame}");
        }
        back_by_key(&mut app, &format!("after {frames} frames"));
        for frame in 0..90 {
            now += FRAME_NS;
            app.frame(now);
            assert!(
                app.can_go_back(),
                "{frames} frames, then {frame} after Back"
            );
        }
        assert_eq!(place(&mut app), (Tab::Pages, 1), "after {frames} frames");
        assert!(app.back(BackEvent::Invoked));
        settle_app(&mut app, &mut now);
        assert_eq!(place(&mut app), (Tab::Home, 1), "after {frames} frames");
        assert!(!app.can_go_back(), "the root leaves the app");
        assert!(!app.back(BackEvent::Invoked), "the root leaves the app");
    }
}

#[test]
fn back_pops_a_started_page_after_a_service_scrolled_and_the_focus_moved() {
    let (mut app, mut now) = opened(LabStart::List, Density::Touch);
    for direction in [Action::ScrollDown, Action::ScrollUp] {
        let u = tree(&mut app);
        let list = scroller(&u, direction).expect("the list scrolls");
        assert!(act(&mut app, list, direction));
        for frame in 0..60 {
            assert!(app.can_go_back(), "{direction:?}, frame {frame}");
            now += FRAME_NS;
            app.frame(now);
            tree(&mut app);
        }
    }
    for press in 0..40 {
        app.key_event(KeyEvent::new(Key::Tab, Modifiers::default()));
        settle_app(&mut app, &mut now);
        assert!(app.can_go_back(), "Tab {press}");
    }
    let u = tree(&mut app);
    let focusable: Vec<_> = u
        .nodes
        .iter()
        .filter(|(_, n)| n.supports_action(Action::Focus))
        .map(|(id, _)| *id)
        .collect();
    assert!(!focusable.is_empty());
    for id in focusable {
        act(&mut app, id, Action::Focus);
        settle_app(&mut app, &mut now);
        assert!(app.can_go_back(), "the focus on {id:?}");
    }
    back_by_key(&mut app, "after the scrolls and the focus");
    settle_app(&mut app, &mut now);
    assert_eq!(place(&mut app), (Tab::Pages, 1));
}
