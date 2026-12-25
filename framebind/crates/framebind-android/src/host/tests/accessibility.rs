//! Accessibility tests: tree updates, the adapter's lifecycle, actions, scrolls and the masked
//! tree handed over on going to the background.

use super::*;

#[test]
fn frame_updates_only_when_changed() {
    let (mut host, probe, _) = attached();
    draw(&mut host, &probe, 0);
    assert!(host.a11y_events().is_empty());
    assert_eq!(host.a11y.trees_built(), 0, "inactive: no tree is built");

    start_a11y(&mut host);
    assert_eq!(host.a11y.trees_built(), 1, "the initial tree");
    assert!(!host.frame(FRAME_NS), "nothing changed");
    assert!(host.a11y_events().is_empty());
    assert_eq!(host.a11y.trees_built(), 1, "no change, no tree");

    // Add one changes the counter's text, which shows in the frame that paints it.
    let plus = node_labelled(&host.core.app.accessibility_tree(), "Add one");
    assert!(act(&mut host, Action::Click, plus));
    assert_eq!(host.a11y_events().len(), 1, "the click's own events");
    assert_eq!(host.a11y.trees_built(), 1, "not painted yet");
    host.frame(2 * FRAME_NS);
    assert_eq!(host.a11y.trees_built(), 2, "one tree for the change");
    assert_eq!(host.a11y_events().len(), 1, "the change's events");
    settle(&mut host, 3);
    let built = host.a11y.trees_built();
    assert!(!host.frame(700 * FRAME_NS));
    assert!(host.a11y_events().is_empty());
    assert_eq!(host.a11y.trees_built(), built, "idle frames build nothing");
}

#[test]
fn deactivation_drops_the_adapter_until_asked_again() {
    let (mut host, probe, _) = attached();
    host.set_a11y_interval_ms(50);
    draw(&mut host, &probe, 0);
    start_a11y(&mut host);
    assert_eq!(host.a11y.trees_built(), 1);
    // A change queued but not raised yet, then accessibility goes off.
    let plus = node_labelled(&host.core.app.accessibility_tree(), "Add one");
    assert!(act(&mut host, Action::Click, plus));
    host.a11y_deactivate();
    assert!(host.a11y_events().is_empty(), "nothing left to raise");
    assert!(host.a11y.adapter_data_sensitive(), "still data-sensitive");
    assert_eq!(
        host.a11y.interval_ns(),
        50_000_000,
        "the platform's interval stays"
    );
    // Changes build nothing while no service asks.
    host.frame(2 * FRAME_NS);
    settle(&mut host, 3);
    assert!(host.a11y_events().is_empty());
    assert_eq!(host.a11y.trees_built(), 0, "inactive: no tree is built");
    // A service asking again gets the tree as it is now.
    start_a11y(&mut host);
    assert_eq!(host.a11y.trees_built(), 1, "the initial tree again");
}

#[test]
fn refused_actions_return_false_and_raise_nothing() {
    let (mut host, probe, _) = attached();
    draw(&mut host, &probe, 0);
    start_a11y(&mut host);
    let tree = host.core.app.accessibility_tree();
    let home = scroller(&tree);
    let plus = node_labelled(&tree, "Add one");

    let built = host.a11y.trees_built();
    // A scroll back at the top moves nothing: TalkBack hears false (its end-of-list cue).
    assert!(!act(&mut host, Action::ScrollUp, home));
    assert!(host.a11y_events().is_empty(), "nothing to raise");
    assert!(!host.core.frame_due);
    assert_eq!(host.a11y.trees_built(), built, "a refusal builds no tree");
    // Since the Pages card's third line (P2 Task 6) the cards no longer fit in portrait:
    // one page reaches the end, and a scroll on past it is refused the same way.
    assert!(
        act(&mut host, Action::ScrollDown, home),
        "a page to the end"
    );
    settle(&mut host, 1);
    drop(host.a11y_events());
    drop(host.core.app.accessibility_tree());
    let built = host.a11y.trees_built();
    assert!(!act(&mut host, Action::ScrollDown, home));
    assert!(host.a11y_events().is_empty());
    assert!(!host.core.frame_due);
    assert_eq!(host.a11y.trees_built(), built, "refusals build no tree");

    // The home screen is covered by the List page: its Add one is gone. The List row is found
    // by its label once a page up brings it back on screen, wherever the page down left it.
    // (Frames go on after the scroll's, which may have run to frame 600.)
    let from = scroll_up_to(&mut host, home, "List", 700);
    let tree = host.core.app.accessibility_tree();
    assert!(act(&mut host, Action::Click, node_labelled(&tree, "List")));
    settle(&mut host, from);
    drop(host.a11y_events());
    assert!(!act(&mut host, Action::Click, plus));
    assert!(
        host.a11y_events().is_empty(),
        "no click event for a refused click"
    );
    assert!(!host.core.frame_due);
}

/// Whether the node labelled `label` lies inside the visible box of the scroller `home`.
fn shows_in(tree: &TreeUpdate, home: NodeId, label: &str) -> bool {
    let bounds = |id: NodeId| {
        tree.nodes
            .iter()
            .find(|(i, _)| *i == id)
            .and_then(|(_, n)| n.bounds())
    };
    let row = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label))
        .and_then(|(_, n)| n.bounds());
    match (row, bounds(home)) {
        (Some(row), Some(view)) => row.y0 >= view.y0 && row.y1 <= view.y1,
        _ => false,
    }
}

/// Scrolls the home screen `home` up a page at a time, frames from `from` on, until the node
/// labelled `label` shows whole; returns the first frame number after the last scroll.
fn scroll_up_to(host: &mut Host, home: NodeId, label: &str, mut from: i64) -> i64 {
    for _ in 0..4 {
        if shows_in(&host.core.app.accessibility_tree(), home, label) {
            return from;
        }
        assert!(act(host, Action::ScrollUp, home), "a page up");
        settle(host, from);
        drop(host.a11y_events());
        from += 600;
    }
    panic!("{label} never shows on the home screen");
}

#[test]
fn scroll_reaches_adapter_once_per_interval_and_rest() {
    let (mut host, probe, _) = attached();
    // In landscape the home screen's cards do not fit, so a drag scrolls them.
    host.resize(Size { w: 2400, h: 1080 });
    draw(&mut host, &probe, 0);
    start_a11y(&mut host);
    let start = host.a11y.trees_built();
    // The drag starts in the page: the tab bar covers the bottom 80 dp of the landscape screen.
    let (x, y) = (1200.0, 700.0);
    host.touch(PointerSample::new(
        ACTION_DOWN,
        0,
        TOOL_TYPE_FINGER,
        x,
        y,
        FRAME_NS,
    ));
    let mut owed_frames = 0;
    // A second of dragging at 60 Hz, events flushed after each frame as Kotlin does.
    for n in 1..=60 {
        let t = n * FRAME_NS;
        host.touch(PointerSample::new(
            ACTION_MOVE,
            0,
            TOOL_TYPE_FINGER,
            x,
            y - 6.0 * n as f32,
            t,
        ));
        host.frame(t);
        drop(host.a11y_events());
        // A held-back change has a frame scheduled for it.
        if let Some(owed) = host.a11y.deadline_ns(&host.core.app) {
            owed_frames += 1;
            assert!(owed > t && owed <= t + 100_000_000);
            assert!(host.next_deadline_ns().is_some_and(|d| d <= owed));
        }
    }
    let during = host.a11y.trees_built() - start;
    assert!((3..=11).contains(&during), "{during} updates in a second");
    assert!(owed_frames > 30, "{owed_frames} frames held a change back");
    // Lifted: the fling runs out, and the frame at the deadline sends the last of it.
    host.touch(PointerSample::new(
        ACTION_UP,
        0,
        TOOL_TYPE_FINGER,
        x,
        y - 360.0,
        61 * FRAME_NS,
    ));
    settle(&mut host, 61);
    drop(host.a11y_events());
    assert_eq!(host.a11y.deadline_ns(&host.core.app), None);
    let handed = host.a11y.last_tree().expect("handed over").clone();
    assert_eq!(
        handed,
        crate::accessibility::tree(&mut host.core.app, host.core.density),
        "the final state"
    );
    let scrolled = handed
        .nodes
        .iter()
        .any(|(_, n)| n.scroll_y().is_some_and(|y| y > 0.0));
    assert!(scrolled, "the drag scrolled");
}

#[test]
fn scroll_positions_reach_the_adapter_in_px() {
    let (mut host, probe, _) = attached();
    // In landscape the home screen's cards do not fit.
    host.resize(Size { w: 2400, h: 1080 });
    draw(&mut host, &probe, 0);
    let t = host.core.app.accessibility_tree();
    let home = scroller(&t);
    assert!(act(&mut host, Action::ScrollDown, home), "a page down");
    settle(&mut host, 1);

    let px = crate::accessibility::tree(&mut host.core.app, host.core.density);
    let dp = host.core.app.accessibility_tree();
    let scale = f64::from(DENSITY);
    let mut scrolled = 0;
    for ((id, d), (px_id, p)) in dp.nodes.iter().zip(&px.nodes) {
        assert_eq!(id, px_id);
        let props = |n: &Node| {
            [
                n.scroll_x(),
                n.scroll_x_min(),
                n.scroll_x_max(),
                n.scroll_y(),
                n.scroll_y_min(),
                n.scroll_y_max(),
            ]
        };
        assert_eq!(props(p), props(d).map(|v| v.map(|v| v * scale)));
        if d.scroll_y().is_some_and(|y| y > 0.0) {
            scrolled += 1;
        }
        assert_eq!(p.bounds(), d.bounds(), "bounds stay in dp");
    }
    assert_eq!(scrolled, 1, "the home screen moved down a page");
}

/// The field's node in the tree last handed to the adapter, and every value in that tree.
fn handed_field(host: &Host) -> (Role, Option<String>, Vec<String>) {
    let tree = host.a11y.last_tree().expect("a tree was handed over");
    let values = tree
        .nodes
        .iter()
        .filter_map(|(_, n)| n.value().map(str::to_owned))
        .collect();
    let field = tree
        .nodes
        .iter()
        .find(|(_, n)| matches!(n.role(), Role::PasswordInput | Role::TextInput))
        .map(|(_, n)| (n.role(), n.value().map(str::to_owned)))
        .expect("the field's node");
    (field.0, field.1, values)
}

/// A focused secret field holding "pw12", revealed, with TalkBack on and the app idle.
fn revealed_field() -> (Host, Probe) {
    let (mut host, probe, _) = focused_field(true);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("pw12")), 1, 0));
    draw(&mut host, &probe, 0);
    start_a11y(&mut host);
    let eye = node_labelled(&host.core.app.accessibility_tree(), "Show password");
    assert!(act(&mut host, Action::Click, eye));
    settle(&mut host, 1);
    drop(host.a11y_events());
    let (role, value, _) = handed_field(&host);
    assert_eq!((role, value.as_deref()), (Role::TextInput, Some("pw12")));
    (host, probe)
}

fn assert_masked_handed_over(host: &mut Host) {
    let (role, value, values) = handed_field(host);
    assert_eq!(
        (role, value.as_deref()),
        (Role::PasswordInput, Some("••••"))
    );
    assert!(
        values.iter().all(|v| !v.contains("pw12")),
        "no node keeps the text: {values:?}"
    );
    assert!(
        !host.a11y_events().is_empty(),
        "the flush raises the change"
    );
}

#[test]
fn background_hands_the_masked_tree_over_at_once() {
    let (mut host, _probe) = revealed_field();
    let built = host.a11y.trees_built();
    host.foreground(false);
    assert_eq!(
        host.a11y.trees_built(),
        built + 1,
        "the frame hands the masked tree over; no second build"
    );
    assert_masked_handed_over(&mut host);
}

#[test]
fn background_without_a_surface_hands_the_masked_tree_over() {
    let (mut host, _probe) = revealed_field();
    host.detach();
    host.foreground(false);
    assert_masked_handed_over(&mut host);
}

#[test]
fn the_core_syncs_accessibility_each_frame() {
    let (mut host, probe, _) = attached();
    draw(&mut host, &probe, 0);
    start_a11y(&mut host);
    let plus = node_labelled(&host.core.app.accessibility_tree(), "Add one");
    assert!(act(&mut host, Action::Click, plus));
    let built = host.a11y.trees_built();
    host.frame(2 * FRAME_NS);
    assert_eq!(
        host.a11y.trees_built(),
        built + 1,
        "the frame's sync hands the adapter the changed tree"
    );
}
