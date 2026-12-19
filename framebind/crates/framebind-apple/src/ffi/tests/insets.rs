//! `framebind_host_insets`: the system bars' insets reach the app's safe area in dp, a repeat
//! costs nothing, and a change settles to rest.

use super::*;

/// What `HostCore` caps one inset at, in physical px (`MAX_INSET_PX`).
const INSET_CAP_PX: f32 = 65_536.0;

/// The title bar of Mac Catalyst at scale 2, in px (32 points, measured on 2026-12-08).
const TITLE_BAR_PX: i32 = 64;

/// A host whose root keeps `Env::safe_area`, at scale 2, and that signal.
fn safe_area_host() -> (i64, Clock, Signal<Edges>) {
    APP_MODE.set(AppMode::SafeArea);
    let (fake, _probe) = FakeBackend::new();
    let (host, clock) = gallery_host(780, 1688, fake);
    APP_MODE.set(AppMode::Declared);
    let area = ENV_SAFE_AREA.take().expect("the root kept Env::safe_area");
    (host, clock, area)
}

/// The app's safe area, in dp.
fn safe_area(host: i64, area: Signal<Edges>) -> Edges {
    host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .update(|| area.get_untracked())
}

/// The top, in dp, of the highest node of the accessibility tree that has a label.
fn highest_top_dp(host: i64) -> f64 {
    let tree = host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .accessibility_tree();
    tree.nodes
        .iter()
        .filter(|(_, node)| node.label().is_some())
        .filter_map(|(_, node)| node.bounds().map(|bounds| bounds.y0))
        .reduce(f64::min)
        .expect("the page has a labelled node")
}

#[test]
fn insets_reach_the_safe_area() {
    let (host, _clock, area) = safe_area_host();
    assert_eq!(safe_area(host, area), Edges::ZERO, "none before the call");
    assert!(framebind_host_insets(host, 10, TITLE_BAR_PX, 20, 40));
    assert_eq!(
        safe_area(host, area),
        Edges {
            start: 5.0,
            top: 32.0,
            end: 10.0,
            bottom: 20.0
        },
        "px at scale 2, each side in its own place"
    );
    framebind_host_destroy(host);
}

#[test]
fn the_gallery_header_starts_below_the_inset() {
    let (host, mut clock) = home_host();
    assert!(highest_top_dp(host) < 32.0, "Home starts at the top");
    assert!(framebind_host_insets(host, 0, TITLE_BAR_PX, 0, 0));
    settle(host, &mut clock);
    assert!(highest_top_dp(host) >= 32.0, "Home starts below the bar");
    click(host, &mut clock, "List");
    let (_, back) = labelled_middles(host)
        .into_iter()
        .find(|(label, _)| label == "Back")
        .expect("the List page has its Back button");
    assert!(back.1 / SCALE > 32.0, "Back sits below the bar: {back:?}");
    assert!(highest_top_dp(host) >= 32.0, "so does the whole page");
    framebind_host_destroy(host);
}

#[test]
fn negative_and_huge_insets_are_clamped() {
    let (host, _clock, area) = safe_area_host();
    assert!(framebind_host_insets(host, 10, 10, 10, 10));
    assert!(framebind_host_insets(host, -5, -5, -5, -5));
    assert_eq!(safe_area(host, area), Edges::ZERO, "-5 is 0");
    assert!(framebind_host_insets(host, i32::MAX, i32::MIN, i32::MAX, 0));
    let capped = INSET_CAP_PX / SCALE;
    assert_eq!(
        safe_area(host, area),
        Edges {
            start: capped,
            top: 0.0,
            end: capped,
            bottom: 0.0
        },
        "the largest is the cap, the smallest is 0"
    );
    framebind_host_destroy(host);
}

#[test]
fn unchanged_insets_want_no_frame() {
    let (host, mut clock) = home_host();
    assert!(framebind_host_insets(host, 0, TITLE_BAR_PX, 0, 0));
    settle(host, &mut clock);
    let mut again = true;
    let ops = heap::ops_here(|| again = framebind_host_insets(host, 0, TITLE_BAR_PX, 0, 0));
    assert!(!again, "the same insets are no change");
    assert_eq!(ops, 0, "and touch no heap");
    assert!(!frame_due(host), "no frame is due");
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "and no timer");
    framebind_host_destroy(host);
}

#[test]
fn changed_insets_want_a_frame() {
    let (host, _clock) = home_host();
    assert!(!frame_due(host), "Home is at rest");
    assert!(framebind_host_insets(host, 0, TITLE_BAR_PX, 0, 0));
    assert!(frame_due(host), "a change asks for a frame");
    framebind_host_destroy(host);
}

/// UI-thread heap operations of one change of the insets through the export: none. The app's own
/// write of the safe area signal reuses its box, and the gallery shell's bindings that read it
/// rerun off the heap.
///
/// History: 10 with one binding reading the safe area (the old shell's layout binding); 14 since
/// the tab shell (gallery redesign task 12), where two bindings read it: the content's box and
/// the tab bar's own box; 2 since effect reruns keep their lists' room (2026-12-17); 0 since a
/// set reuses its box (2026-12-18).
const CHANGED_INSETS_HEAP_OPS: u64 = 0;

#[test]
fn changed_insets_count_their_heap() {
    let (host, mut clock) = home_host();
    // One earlier change warms the paths a first change builds.
    assert!(framebind_host_insets(host, 0, 2 * TITLE_BAR_PX, 0, 0));
    settle(host, &mut clock);
    let ops = heap::ops_here(|| {
        assert!(framebind_host_insets(host, 0, TITLE_BAR_PX, 0, 0));
    });
    assert_eq!(ops, CHANGED_INSETS_HEAP_OPS, "the change's heap operations");
    framebind_host_destroy(host);
}

#[test]
fn changed_insets_settle_to_rest() {
    let (host, mut clock) = home_host();
    assert!(framebind_host_insets(host, 0, TITLE_BAR_PX, 0, 0));
    settle(host, &mut clock);
    let drawn = framebind_host_submitted_frames(host);
    assert!(
        !framebind_host_frame(host, clock.next()),
        "no frame at rest"
    );
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "no timer");
    assert!(!frame_due(host), "no frame due");
    assert_eq!(framebind_host_submitted_frames(host), drawn, "none drawn");
    framebind_host_destroy(host);
}

#[test]
fn a_zero_or_destroyed_handle_takes_no_insets() {
    assert!(!framebind_host_insets(0, 0, TITLE_BAR_PX, 0, 0));
    let host = new_host();
    framebind_host_destroy(host);
    assert!(!framebind_host_insets(host, 0, TITLE_BAR_PX, 0, 0));
}
