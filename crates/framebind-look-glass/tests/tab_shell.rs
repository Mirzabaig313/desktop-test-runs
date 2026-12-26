//! The gallery's tab shell under the Glass look's floating bar: the page runs under the capsule
//! to the window's bottom edge, its last row comes to rest above the capsule, a tap on the
//! capsule stays on the bar while one beside it reaches the page, a pushed page (the List page)
//! takes the room too, a dialog's scrim covers the capsule and takes its taps, the keyboard takes
//! the bar and its room away, and accessibility services read the page before the bar.

use framebind_core::Edges;
use framebind_gallery::{Layout, gallery_with_looks};
use framebind_look_glass::GLASS;
use framebind_test::accesskit::{Action, Role};
use framebind_test::{Finder, TestApp, TestAppConfig};

const SCALE: f32 = 2.0;
const WIDTH_DP: f32 = 400.0;
const HEIGHT_DP: f32 = 800.0;
/// The gesture inset at the bottom, in dp: below the capsule's own 26 dp margin.
const SAFE_BOTTOM_DP: f32 = 24.0;
/// The capsule's height and its margin above the bottom edge, in the Glass look.
const CAPSULE_DP: f64 = 62.0;
const MARGIN_DP: f64 = 26.0;

/// The gallery in the Glass look and layout, in a phone-sized window.
fn gallery() -> TestApp {
    let mut app = TestApp::from_config(
        TestAppConfig {
            width_px: (WIDTH_DP * SCALE) as u32,
            height_px: (HEIGHT_DP * SCALE) as u32,
            scale: SCALE,
            safe_area: Edges {
                bottom: SAFE_BOTTOM_DP,
                ..Edges::default()
            },
            ..TestAppConfig::default()
        },
        || gallery_with_looks(GLASS, GLASS, Layout::Glass),
    );
    app.settle();
    app
}

fn page() -> Finder {
    Finder::role(Role::ScrollView)
}

/// Pages the page forward until it is at its end.
fn to_the_end(app: &mut TestApp) {
    to_the_end_of(app, &page());
}

/// Pages the scroller `scroller` finds forward until it is at its end.
fn to_the_end_of(app: &mut TestApp, scroller: &Finder) {
    // The List page holds 10,000 rows: about a thousand pages.
    for _ in 0..3_000 {
        if !app.accessibility_action(scroller, Action::ScrollDown) {
            app.settle();
            return;
        }
        app.settle();
    }
    panic!("the page never reached its end");
}

/// How far the page scrolls, in dp, as it tells accessibility services.
fn scroll_max(app: &mut TestApp) -> f64 {
    let id = app.node(&page()).id;
    let tree = app.tree();
    let (_, node) = tree
        .nodes
        .iter()
        .find(|(n, _)| *n == id)
        .expect("the page's node");
    node.scroll_y_max().expect("a scroll range")
}

#[test]
fn the_page_runs_under_the_capsule() {
    let mut app = gallery();
    let bar = app.node(&Finder::label("Tabs")).bounds_dp;
    let page = app.node(&page()).bounds_dp;
    assert!(
        (page.y1 - f64::from(HEIGHT_DP)).abs() < 0.5,
        "the page ends at {}, the window's edge",
        page.y1
    );
    let gap = f64::from(HEIGHT_DP) - bar.y1;
    assert!((gap - MARGIN_DP).abs() < 0.5, "{gap} dp above the edge");
    assert!((bar.y1 - bar.y0 - CAPSULE_DP).abs() < 0.5);
}

#[test]
fn the_last_row_rests_above_the_capsule() {
    let mut app = gallery();
    to_the_end(&mut app);
    let bar = app.node(&Finder::label("Tabs")).bounds_dp;
    let lowest = app
        .nodes(&Finder::role(Role::ListItem))
        .into_iter()
        .map(|n| n.bounds_dp.y1)
        .fold(0.0_f64, f64::max);
    assert!(
        lowest <= bar.y0 + 0.5 && lowest > bar.y0 - 80.0,
        "the last row ends at {lowest}, the capsule starts at {}",
        bar.y0
    );
}

/// A page pushed on a tab takes the room too: the List page, a virtual list under the bars, comes
/// to rest with its last row above the capsule.
#[test]
fn a_pushed_list_page_rests_above_the_capsule() {
    let mut app = gallery();
    app.tap(&Finder::label("List").and_role(Role::ListItem));
    app.settle();
    assert!(app.shows(&Finder::label("Back")), "the List page opened");
    // The List page's rows are a virtual list, a list to accessibility services.
    to_the_end_of(&mut app, &Finder::role(Role::List));
    let bar = app.node(&Finder::label("Tabs")).bounds_dp;
    let lowest = app
        .nodes(&Finder::role(Role::ListItem))
        .into_iter()
        .map(|n| n.bounds_dp.y1)
        .fold(0.0_f64, f64::max);
    assert!(
        lowest <= bar.y0 + 0.5 && lowest > bar.y0 - 120.0,
        "the last row ends at {lowest}, the capsule starts at {}",
        bar.y0
    );
}

#[test]
fn a_tap_on_the_capsule_stays_on_the_bar() {
    let mut app = gallery();
    let bar = app.node(&Finder::label("Tabs")).bounds_dp;
    // Between two tabs' labels, over the page's rows: the bar takes it.
    let (x, y) = (bar.x0 + 4.0, (bar.y0 + bar.y1) / 2.0);
    app.tap_at(x as f32, y as f32);
    app.settle();
    assert!(
        !app.shows(&Finder::label("Back")),
        "no page opened under the bar"
    );
}

#[test]
fn a_tap_beside_the_capsule_reaches_the_page() {
    let mut app = gallery();
    let bar = app.node(&Finder::label("Tabs")).bounds_dp;
    // Below the capsule, in its margin: find a page that puts a row there, then tap it.
    let y = (bar.y1 + f64::from(HEIGHT_DP)) / 2.0;
    let x = f64::from(WIDTH_DP) / 2.0;
    for _ in 0..50 {
        let under = app
            .nodes(&Finder::role(Role::ListItem))
            .into_iter()
            .any(|n| {
                let b = n.bounds_dp;
                b.x0 < x && x < b.x1 && b.y0 + 2.0 < y && y < b.y1 - 2.0
            });
        if under {
            app.tap_at(x as f32, y as f32);
            app.settle();
            assert!(app.shows(&Finder::label("Back")), "the row's page opened");
            return;
        }
        // A small step: an accessibility page moves the rows by most of a screen.
        app.drag((200.0, 500.0), (200.0, 470.0), 6);
        app.settle();
    }
    panic!("no row came under the capsule's margin");
}

/// The Widgets page (on the Pages tab) with its dialog open; returns the box of the Home tab, in
/// dp, read before the dialog hid the bar from accessibility services.
fn widgets_dialog(app: &mut TestApp) -> framebind_test::accesskit::Rect {
    app.tap(&Finder::label("Pages").and_role(Role::Tab));
    app.settle();
    app.tap(&Finder::label("Widgets").and_role(Role::ListItem));
    app.settle();
    let home = app
        .node(&Finder::label("Home").and_role(Role::Tab))
        .bounds_dp;
    assert!(app.accessibility_action(&Finder::label("Open dialog"), Action::Click));
    app.settle();
    assert!(
        app.shows(&Finder::label("Delete note?")),
        "the dialog shows"
    );
    home
}

/// The dialog's scrim is painted over the capsule: the last full-window quad of the frame comes
/// after the bar's glass and its words, so the bar is dimmed with the page.
#[test]
fn a_dialog_scrim_covers_the_capsule() {
    let mut app = gallery();
    let home = widgets_dialog(&mut app);
    let scene = app.scene();
    let i = framebind_render::testing::instances(scene);
    let (w, h) = (WIDTH_DP * SCALE, HEIGHT_DP * SCALE);
    let scrim = i
        .quads
        .iter()
        .rposition(|q| {
            q.bounds[0] <= 0.0 && q.bounds[1] <= 0.0 && q.bounds[2] >= w && q.bounds[3] >= h
        })
        .expect("a scrim over the window");
    let capsule = i
        .glass
        .iter()
        .position(|g| {
            // The capsule starts a few dp above its tabs; the dialog's card is far higher.
            let top = f64::from(g.bounds[1]) / f64::from(SCALE);
            top <= home.y0 && top > home.y0 - 30.0
        })
        .expect("the capsule's glass");
    // Draw order: the batches in order, the scrim's quad after the capsule's glass and words.
    let (mut glass_at, mut scrim_at) = (None, None);
    for (n, b) in scene.batches().iter().enumerate() {
        use framebind_render::scene::Kind;
        let holds = |at: usize| b.range.contains(&(at as u32));
        if b.kind == Kind::Glass && holds(capsule) {
            glass_at = Some(n);
        }
        if b.kind == Kind::Quad && holds(scrim) {
            scrim_at = Some(n);
        }
    }
    let (glass_at, scrim_at) = (glass_at.expect("drawn"), scrim_at.expect("drawn"));
    assert!(
        scrim_at > glass_at,
        "the scrim (batch {scrim_at}) over the capsule ({glass_at})"
    );
}

/// A tap on a tab of the capsule while the dialog shows reaches the scrim, which closes the
/// dialog: no tab is switched, so the page under the dialog stays.
#[test]
fn a_tap_under_a_dialog_switches_no_tab() {
    let mut app = gallery();
    let home = widgets_dialog(&mut app);
    let (x, y) = ((home.x0 + home.x1) / 2.0, (home.y0 + home.y1) / 2.0);
    app.tap_at(x as f32, y as f32);
    app.settle();
    assert!(
        !app.shows(&Finder::label("Delete note?")),
        "the scrim closed the dialog"
    );
    assert!(
        app.shows(&Finder::label("Widgets")),
        "the Widgets page stays"
    );
    let chosen = app.node(&Finder::label("Pages").and_role(Role::Tab));
    let tree = app.tree();
    let (_, pages) = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == chosen.id)
        .expect("the Pages tab");
    assert_eq!(
        pages.is_selected(),
        Some(true),
        "the Pages tab is still chosen"
    );
}

#[test]
fn the_keyboard_takes_the_bar_and_its_room() {
    let mut app = gallery();
    let before = scroll_max(&mut app);
    let keyboard = 300.0;
    app.app_mut().set_keyboard_inset(keyboard);
    app.app_mut().set_safe_area(Edges {
        bottom: keyboard,
        ..Edges::default()
    });
    app.settle();
    assert!(!app.shows(&Finder::label("Tabs")), "the bar went");
    let after = scroll_max(&mut app);
    // The page lost the keyboard's height and the bar's room (its capsule and margin).
    let change = after - before;
    let expected = f64::from(keyboard) - (CAPSULE_DP + MARGIN_DP);
    assert!(
        (change - expected).abs() < 0.5,
        "{change} against {expected}"
    );
}

#[test]
fn accessibility_reads_the_page_then_the_bar() {
    let mut app = gallery();
    let page = app.node(&page()).id;
    let bar = app.node(&Finder::label("Tabs")).id;
    let order: Vec<_> = app.tree().nodes.iter().map(|(id, _)| *id).collect();
    let at = |id| order.iter().position(|n| *n == id).expect("in the tree");
    assert!(at(page) < at(bar), "the page first");
}
