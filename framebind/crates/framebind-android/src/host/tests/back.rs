//! System Back on a page pushed at the start, through the calls `HostActivity` makes: the back
//! callback is registered while [`Host::can_go_back`] is true, so a false one while a page can be
//! popped makes Android leave the app.

use super::*;
use framebind_gallery::LabStart;

/// `KeyEvent.KEYCODE_BACK`: its Down goes on to the activity after the callback got its start.
const KEYCODE_BACK: i32 = 4;

/// The gallery started on its List page, with its surface, not drawn yet.
fn on_the_list() -> (Host, Probe, Arc<Mutex<Vec<String>>>) {
    attached_with(AppConfig::new(|| LabStart::List.root()))
}

/// A Back key as Android 17 gives it: the start, the key's Down, then the back at its Up.
fn press_back(host: &mut Host, at: &str) {
    assert!(host.can_go_back(), "{at}: before");
    assert!(host.back(BACK_STARTED, 0.0, EDGE_NONE), "{at}: the start");
    assert!(host.can_go_back(), "{at}: after the start");
    assert!(
        !host.key(KEYCODE_BACK, 0, 0, false, false).handled,
        "{at}: the key goes on"
    );
    assert!(host.can_go_back(), "{at}: after the key's Down");
    assert!(host.back(BACK_INVOKED, 0.0, EDGE_NONE), "{at}: the back");
}

/// The List page went, and the two Backs after it: to Home, then out of the app.
fn assert_popped_to_the_root(host: &mut Host, at: &str) {
    assert!(host.can_go_back(), "{at}: the Pages tab goes back to Home");
    assert!(host.back(BACK_INVOKED, 0.0, EDGE_NONE), "{at}: to Home");
    assert!(!host.can_go_back(), "{at}: Home leaves the app");
    assert!(!host.back(BACK_INVOKED, 0.0, EDGE_NONE), "{at}: Home");
}

#[test]
fn back_never_leaves_while_the_started_page_comes_in() {
    for frames in 0..45 {
        let (mut host, _probe, _) = on_the_list();
        for n in 0..frames {
            assert!(host.can_go_back(), "frame {n} of {frames}");
            host.frame(n * FRAME_NS);
        }
        let at = format!("after {frames} frames");
        press_back(&mut host, &at);
        assert_popped_to_the_root(&mut host, &at);
    }
}

#[test]
fn back_stays_the_apps_through_what_the_activity_tells_the_host() {
    let (mut host, _probe, _) = on_the_list();
    settle(&mut host, 0);
    let mut n = 1_000;
    let mut check = |host: &mut Host, what: &str| {
        assert!(host.can_go_back(), "{what}");
        for _ in 0..30 {
            n += 1;
            host.frame(n * FRAME_NS);
            assert!(host.can_go_back(), "{what}: in the frames after it");
        }
    };
    host.active(true);
    check(&mut host, "resumed");
    host.insets(0, 130, 0, 60);
    check(&mut host, "insets");
    host.keyboard_inset(800);
    check(&mut host, "a keyboard");
    host.keyboard_inset(0);
    check(&mut host, "no keyboard");
    host.config(DENSITY, 1.3, 300, true);
    check(&mut host, "a new configuration");
    host.active(false);
    host.foreground(false);
    assert!(host.can_go_back(), "stopped");
    host.foreground(true);
    host.active(true);
    check(&mut host, "started again");
    start_a11y(&mut host);
    check(&mut host, "a service");
    for direction in [Action::ScrollDown, Action::ScrollUp] {
        let tree = host.core.app.accessibility_tree();
        let mut nodes = tree.nodes.iter();
        let (list, _) = nodes
            .find(|(_, node)| node.supports_action(direction))
            .expect("the list scrolls");
        assert!(act(&mut host, direction, *list), "{direction:?}");
        check(&mut host, "a service's scroll");
    }
    host.a11y_deactivate();
    check(&mut host, "the service gone");
    press_back(&mut host, "after all of it");
    assert_popped_to_the_root(&mut host, "after all of it");
}

#[cfg(feature = "lab")]
#[test]
fn a_lab_build_logs_the_answers_to_back() {
    let (mut host, _probe, log_lines) = on_the_list();
    let back_lines = || -> Vec<String> {
        let lines = log_lines.lock().expect("log");
        let back = lines.iter().filter(|l| l.starts_with("back"));
        back.cloned().collect()
    };
    assert!(host.can_go_back() && host.can_go_back());
    host.back(BACK_STARTED, 0.0, EDGE_NONE);
    host.back(BACK_PROGRESS, 0.5, EDGE_NONE);
    host.back(BACK_INVOKED, 0.0, EDGE_NONE);
    host.back(BACK_INVOKED, 0.0, EDGE_NONE);
    assert!(!host.can_go_back());
    host.back(BACK_INVOKED, 0.0, EDGE_NONE);
    assert_eq!(
        back_lines(),
        [
            "back_wanted=1",
            "back kind=0 handled=1",
            "back kind=3 handled=1",
            "back kind=3 handled=1",
            "back_wanted=0",
            "back kind=3 handled=0",
        ]
    );
}
