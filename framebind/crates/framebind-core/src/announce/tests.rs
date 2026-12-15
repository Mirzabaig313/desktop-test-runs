use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, ActionRequest, Live, Node, NodeId, Rect, Role, TreeId, TreeUpdate};
use accesskit_consumer::{FilterResult, NodeRef, TreeChangeHandler, common_filter};
use framebind_layout::{Dimension, LayoutStyle};
use framebind_text::{Font, TextPainter};

use super::{
    ANNOUNCE_KEEP_MS, Announcement, MAX_ANNOUNCE_CHARS, MAX_ANNOUNCEMENTS, Urgency, announce,
    announcer,
};
use crate::element::wipes;
use crate::{AccessibilityChange, App, BuildCx, Env};

const FONT: &[u8] = include_bytes!("../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");
const FRAME_NS: i64 = 16_666_667;
const KEEP_NS: i64 = ANNOUNCE_KEEP_MS as i64 * 1_000_000;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// A painted app with one tappable box (and its env), its first tree taken, a service
/// active.
fn app_with_env() -> (App, Env) {
    let out = Rc::new(Cell::new(None));
    let o = Rc::clone(&out);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(50.0),
                ..LayoutStyle::default()
            });
            cx.on_tap(root, || {});
            o.set(Some(cx.env()));
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.take_accessibility_change());
    drop(app.accessibility_tree());
    app.set_accessibility_active(true);
    (app, out.get().expect("built"))
}

fn app() -> App {
    app_with_env().0
}

/// The live nodes of `update`: the announcements.
fn live(update: &TreeUpdate) -> Vec<(NodeId, &Node)> {
    update
        .nodes
        .iter()
        .filter(|(_, n)| n.live().is_some())
        .map(|(id, n)| (*id, n))
        .collect()
}

fn texts(update: &TreeUpdate) -> Vec<&str> {
    live(update).iter().filter_map(|(_, n)| n.value()).collect()
}

/// What Android's adapter turns into a live-region event, by its own rule (`node_added`,
/// `node_updated` in `vendor/accesskit_android/src/adapter.rs`): an included node that is
/// live and has a content description (a label's value), when added, or when its
/// description or politeness changed or it was filtered out before. Also counts every
/// update of a live node, changed or not.
#[derive(Default)]
struct Spoken {
    said: Vec<(String, Live)>,
    live_updates: usize,
}

impl Spoken {
    /// What was said, by text: the consumer reports changed nodes in no fixed order (it
    /// walks a hash map), so tests compare this, never `said` as it came.
    fn sorted(&self) -> Vec<(String, Live)> {
        let mut said = self.said.clone();
        said.sort_by(|a, b| a.0.cmp(&b.0));
        said
    }

    fn speaks(node: &NodeRef) -> Option<(String, Live)> {
        let included = common_filter(node) == FilterResult::Include;
        (included && node.live() != Live::Off)
            .then(|| node.value())
            .flatten()
            .map(|text| (text, node.live()))
    }
}

impl TreeChangeHandler for Spoken {
    fn node_added(&mut self, node: &NodeRef) {
        self.said.extend(Self::speaks(node));
    }
    fn node_updated(&mut self, old: &NodeRef, new: &NodeRef) {
        if new.live() != Live::Off {
            self.live_updates += 1;
        }
        if let Some((text, live)) = Self::speaks(new)
            && (old.value().as_deref() != Some(text.as_str())
                || old.live() != live
                || common_filter(old) != FilterResult::Include)
        {
            self.said.push((text, live));
        }
    }
    fn focus_moved(&mut self, _: Option<&NodeRef>, _: Option<&NodeRef>) {}
    fn node_removed(&mut self, _: &NodeRef) {}
}

/// Applies the app's next tree to `consumer`, as the adapter does, and says what it raised.
fn replay(app: &mut App, consumer: &mut accesskit_consumer::Tree) -> (TreeUpdate, Spoken) {
    let update = app.accessibility_tree();
    let mut spoken = Spoken::default();
    consumer.update_and_process_changes(update.clone(), &mut spoken);
    (update, spoken)
}

fn polite(text: &str) -> (String, Live) {
    (text.to_owned(), Live::Polite)
}

#[test]
fn an_announcement_appears_in_the_next_tree_update_as_a_live_change() {
    let mut app = app();
    let mut consumer = accesskit_consumer::Tree::new(app.accessibility_tree(), false);
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::None);

    app.update(|| announce("Copied", Urgency::Polite));
    assert_eq!(app.pending_announcements(), 1, "seen without a build");
    assert_eq!(
        app.accessibility_urgency(),
        AccessibilityChange::Urgent,
        "sent at once"
    );
    assert!(app.take_accessibility_change());
    let (update, spoken) = replay(&mut app, &mut consumer);
    assert_eq!(app.pending_announcements(), 0, "handed over");
    let found = live(&update);
    assert_eq!(found.len(), 1, "one node");
    let (id, node) = found[0];
    assert_eq!(node.role(), Role::Label);
    assert_eq!(node.value(), Some("Copied"));
    assert_eq!(node.live(), Some(Live::Polite));
    // Nothing to touch, focus or click: no size, no action.
    assert_eq!(node.bounds(), Some(Rect::ZERO));
    assert!(node.is_touch_transparent());
    for action in [Action::Click, Action::Focus] {
        assert!(!node.supports_action(action), "{action:?}");
    }
    assert_eq!(
        update.nodes[0].1.children().last(),
        Some(&id),
        "under the root"
    );
    // Not the app's to act on.
    assert_eq!(app.a11y_key(id), None);
    assert!(!app.accessibility_action(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: id,
        data: None,
    }));
    // The adapter's view of it: one node added that is included, live and described.
    assert_eq!(spoken.sorted(), [polite("Copied")]);

    // The same text again is heard again, on a fresh node; the first one stays as it was.
    app.update(|| announce("Copied", Urgency::Assertive));
    let (update, spoken) = replay(&mut app, &mut consumer);
    let found = live(&update);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].0, id, "kept, same id");
    assert_ne!(found[1].0, id, "a node id never used before");
    assert_eq!(found[1].1.live(), Some(Live::Assertive));
    assert_eq!(spoken.sorted(), [("Copied".to_owned(), Live::Assertive)]);

    // An empty text says nothing.
    app.update(|| announce("", Urgency::Polite));
    assert_eq!(app.pending_announcements(), 0);
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::None);
}

#[test]
fn a_shown_announcement_survives_an_immediate_urgent_update_and_is_not_spoken_twice() {
    let (mut app, env) = app_with_env();
    let mut consumer = accesskit_consumer::Tree::new(app.accessibility_tree(), false);
    app.update(|| announce("Copied", Urgency::Polite));
    let (first, spoken) = replay(&mut app, &mut consumer);
    assert_eq!(spoken.sorted(), [polite("Copied")]);
    let (id, node) = live(&first)[0];
    let node = node.clone();

    // An urgent change in the same frame (the focus moves): a new update at once, before
    // a screen reader may have fetched the node. It is still there, unchanged, so it
    // raises nothing again.
    let root = app
        .a11y_key(first.nodes[0].1.children()[0])
        .expect("the box")
        .0;
    app.update(|| env.focus.set(Some(root)));
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::Urgent);
    assert!(app.take_accessibility_change());
    let (second, spoken) = replay(&mut app, &mut consumer);
    let kept = live(&second);
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].0, kept[0].1), (id, &node), "same id, same node");
    assert!(spoken.said.is_empty(), "not spoken twice");
    assert_eq!(spoken.live_updates, 0, "not even reported as updated");

    // Another announcement next to it: only the new one is spoken.
    app.update(|| announce("Saved", Urgency::Polite));
    let (third, spoken) = replay(&mut app, &mut consumer);
    assert_eq!(texts(&third), ["Copied", "Saved"]);
    assert_eq!(spoken.sorted(), [polite("Saved")]);
}

#[test]
fn a_shown_announcement_leaves_after_a_second_and_is_wiped_then() {
    let mut app = app();
    let mut consumer = accesskit_consumer::Tree::new(app.accessibility_tree(), false);
    app.update(|| announce("Copied", Urgency::Polite));
    let before = wipes();
    let (first, _) = replay(&mut app, &mut consumer);
    let id = live(&first)[0].0;
    assert_eq!(wipes(), before, "not wiped at the hand-over");
    // Its time counts from the next frame.
    assert!(app.frame(FRAME_NS).is_none());
    let expiry = FRAME_NS + KEEP_NS;
    assert_eq!(app.next_deadline_ns(), Some(expiry));
    // Every build until then keeps it.
    drop(app.frame(expiry - 1));
    assert!(!app.update(|| announcer().has_expired()), "not yet");
    let (kept, spoken) = replay(&mut app, &mut consumer);
    assert_eq!(live(&kept).first().map(|(n, _)| *n), Some(id));
    assert!(spoken.said.is_empty());
    assert_eq!(wipes(), before);

    // At expiry: the next build leaves it out, and its text is wiped then.
    drop(app.frame(expiry));
    assert_ne!(app.accessibility_urgency(), AccessibilityChange::None);
    assert_eq!(wipes(), before, "not before the build that drops it");
    let (gone, spoken) = replay(&mut app, &mut consumer);
    assert!(live(&gone).is_empty(), "left out");
    assert!(spoken.said.is_empty(), "a removal says nothing");
    assert_eq!(wipes(), before + 1, "wiped as its node leaves");
}

#[test]
fn the_expiry_update_is_routine_and_requests_nothing_more() {
    let mut app = app();
    assert_eq!(app.next_deadline_ns(), None, "idle");
    app.update(|| announce("Copied", Urgency::Polite));
    drop(app.accessibility_tree());
    // One extra frame: the timer, armed outside a frame, counts from the next one.
    assert_eq!(
        app.next_deadline_ns(),
        Some(0),
        "due: a frame to count from"
    );
    assert!(app.frame(FRAME_NS).is_none(), "nothing to paint");
    let expiry = FRAME_NS + KEEP_NS;
    assert_eq!(
        app.next_deadline_ns(),
        Some(expiry),
        "then idle until expiry"
    );
    // Builds in between arm nothing more.
    drop(app.accessibility_tree());
    assert_eq!(app.next_deadline_ns(), Some(expiry));
    // The expiry frame: a routine change (a platform may hold it for its interval).
    assert!(app.frame(expiry).is_none());
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::Routine);
    assert!(app.take_accessibility_change());
    assert!(live(&app.accessibility_tree()).is_empty());
    // And nothing after it.
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::None);
    assert_eq!(
        app.next_deadline_ns(),
        None,
        "nothing ticks with nothing shown"
    );
    assert!(app.frame(expiry + KEEP_NS).is_none());
    assert!(!app.take_accessibility_change());
}

#[test]
fn the_expiry_draws_no_frame_before_due() {
    let mut app = app();
    app.update(|| announce("Copied", Urgency::Polite));
    drop(app.accessibility_tree());
    assert!(app.frame(FRAME_NS).is_none(), "the timer counts from here");
    let expiry = FRAME_NS + KEEP_NS;
    // Inside the lead (one 60 Hz frame) that a plain timer gets, a frame would draw nothing.
    for before in [2 * FRAME_NS, FRAME_NS, 8_000_000] {
        let now = expiry - before;
        assert!(app.frame(now).is_none(), "no frame {before} ns early");
        assert_eq!(app.next_deadline_ns(), Some(expiry), "{before} ns early");
    }
    // Due: the frame runs the timer, which only marks the tree changed, so it draws nothing.
    assert!(app.frame(expiry).is_none());
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::Routine);
}

#[test]
fn an_announcement_waits_for_a_due_paint_and_takes_a_held_change_along() {
    let mut app = app();
    // A routine change, held back by the platform (not taken).
    app.set_viewport(300, 400, 1.0);
    drop(app.frame(FRAME_NS));
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::Routine);
    // An announcement makes it urgent: both go in one build.
    app.update(|| announce("Saved", Urgency::Polite));
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::Urgent);
    assert!(app.take_accessibility_change());
    let update = app.accessibility_tree();
    assert_eq!(texts(&update), ["Saved"]);
    assert_eq!(update.nodes[0].1.bounds().map(|b| b.x1), Some(300.0));
    assert_eq!(
        app.accessibility_urgency(),
        AccessibilityChange::None,
        "taken"
    );

    // While a paint is due, it waits for it, like any change.
    app.set_viewport(200, 400, 1.0);
    app.update(|| announce("Done", Urgency::Polite));
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::None);
    assert!(!app.take_accessibility_change());
    drop(app.frame(2 * FRAME_NS));
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::Urgent);
    assert!(app.take_accessibility_change());
    assert_eq!(texts(&app.accessibility_tree()), ["Saved", "Done"]);
}

#[test]
fn nothing_is_kept_while_accessibility_is_off() {
    let mut app = app();
    app.set_accessibility_active(false);
    let before = wipes();
    app.update(|| announce("Copied", Urgency::Assertive));
    assert_eq!(wipes(), before + 1, "dropped at once, wiped");
    assert_eq!(app.pending_announcements(), 0, "nothing kept");
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::None);
    assert!(!app.take_accessibility_change());
    assert!(texts(&app.accessibility_tree()).is_empty(), "nothing built");

    // Turning it off drops what waits and what is shown, wiped.
    app.set_accessibility_active(true);
    app.update(|| announce("one", Urgency::Polite));
    drop(app.accessibility_tree());
    app.update(|| announce("two", Urgency::Polite));
    let before = wipes();
    app.set_accessibility_active(false);
    assert_eq!(wipes(), before + 2);
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::None);
    assert!(texts(&app.accessibility_tree()).is_empty());
    assert_eq!(app.next_deadline_ns(), None, "its timer cancelled");
    // And on again, the next one is heard.
    app.set_accessibility_active(true);
    app.update(|| announce("three", Urgency::Polite));
    assert_eq!(texts(&app.accessibility_tree()), ["three"]);
}

#[test]
fn a_burst_keeps_the_latest_four() {
    let mut app = app();
    let mut consumer = accesskit_consumer::Tree::new(app.accessibility_tree(), false);
    let before = wipes();
    app.update(|| {
        for n in 1..=MAX_ANNOUNCEMENTS + 2 {
            announce(format!("message {n}"), Urgency::Polite);
        }
    });
    assert_eq!(wipes(), before + 2, "the two oldest went, wiped");
    assert_eq!(app.pending_announcements(), MAX_ANNOUNCEMENTS);
    let (update, spoken) = replay(&mut app, &mut consumer);
    let four = ["message 3", "message 4", "message 5", "message 6"];
    assert_eq!(texts(&update), four, "oldest first");
    let ids: Vec<_> = live(&update).iter().map(|(id, _)| *id).collect();
    assert_eq!(update.nodes[0].1.children()[1..], ids[..], "in order");
    // The adapter is told of each: four events (in no fixed order).
    assert_eq!(spoken.sorted(), four.map(polite));

    // Shown and waiting share the cap: two more push the two oldest shown out.
    let before = wipes();
    app.update(|| {
        announce("a", Urgency::Polite);
        announce("b", Urgency::Assertive);
    });
    assert_eq!(wipes(), before + 2, "the two oldest shown went, wiped");
    let (update, spoken) = replay(&mut app, &mut consumer);
    assert_eq!(texts(&update), ["message 5", "message 6", "a", "b"]);
    assert_eq!(
        spoken.sorted(),
        [polite("a"), ("b".to_owned(), Live::Assertive)],
        "only the new ones"
    );
    assert_eq!(MAX_ANNOUNCEMENTS, 4);
}

#[test]
fn long_texts_are_cut_at_a_char_boundary() {
    assert_eq!(MAX_ANNOUNCE_CHARS, 1_000);
    let mut app = app();
    let before = wipes();
    app.update(|| announce("x".repeat(2_500), Urgency::Polite));
    assert_eq!(wipes(), before + 1, "the long original is wiped");
    // A multi-byte character at the boundary is kept whole; the one after it goes.
    let edge = format!("{}日本", "a".repeat(MAX_ANNOUNCE_CHARS - 1));
    app.update(|| announce(edge, Urgency::Polite));
    // Exactly at the limit: kept as it is, nothing wiped.
    let exact = "b".repeat(MAX_ANNOUNCE_CHARS);
    let before = wipes();
    app.update(|| announce(exact.clone(), Urgency::Polite));
    assert_eq!(wipes(), before);
    let update = app.accessibility_tree();
    let got = texts(&update);
    assert_eq!(got[0], "x".repeat(MAX_ANNOUNCE_CHARS));
    assert_eq!(got[1], format!("{}日", "a".repeat(MAX_ANNOUNCE_CHARS - 1)));
    assert_eq!(got[2], exact);
    for text in got {
        assert_eq!(text.chars().count(), MAX_ANNOUNCE_CHARS);
    }
}

#[test]
fn an_effect_on_backgrounding_cannot_leave_an_announcement() {
    let ran = Rc::new(Cell::new(0));
    let r = Rc::clone(&ran);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(50.0),
                ..LayoutStyle::default()
            });
            let env = cx.env();
            let r = Rc::clone(&r);
            crate::effect(move || {
                if !env.foreground.get() {
                    r.set(r.get() + 1);
                    announce("Paused", Urgency::Polite);
                }
            });
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    drop(app.frame(0));
    app.take_accessibility_change();
    drop(app.accessibility_tree());
    app.set_accessibility_active(true);

    let before = wipes();
    app.set_foreground(false);
    assert_eq!(ran.get(), 1, "the effect announced as the app left");
    assert_eq!(wipes(), before + 1, "its text wiped at once");
    assert_eq!(app.pending_announcements(), 0, "nothing kept");
    assert!(texts(&app.accessibility_tree()).is_empty(), "nothing shown");
    assert_eq!(app.next_deadline_ns(), None, "no timer that could not fire");
    // Back in the foreground: nothing stale is spoken.
    app.set_foreground(true);
    drop(app.frame(FRAME_NS));
    assert!(texts(&app.accessibility_tree()).is_empty());
}

#[test]
fn announce_in_the_background_is_dropped_and_wiped() {
    let mut app = app();
    app.set_foreground(false);
    drop(app.frame(FRAME_NS));
    app.take_accessibility_change();
    drop(app.accessibility_tree());
    // A plugin reply delivered while backgrounded (its callback runs through the runtime).
    let before = wipes();
    app.update(|| announce("Reply", Urgency::Assertive));
    assert_eq!(wipes(), before + 1, "dropped and wiped at once");
    assert_eq!(app.pending_announcements(), 0);
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::None);
    assert!(texts(&app.accessibility_tree()).is_empty());
    assert_eq!(app.next_deadline_ns(), None);
    // Back in the foreground: nothing stale, and a new one is heard again.
    app.set_foreground(true);
    drop(app.frame(2 * FRAME_NS));
    assert!(texts(&app.accessibility_tree()).is_empty(), "nothing stale");
    app.update(|| announce("Back", Urgency::Polite));
    assert_eq!(texts(&app.accessibility_tree()), ["Back"]);
}

#[test]
fn lock_and_background_drop_every_announcement() {
    type Drop_ = fn(&mut App);
    let lock: Drop_ = App::clear_text_caches;
    let background: Drop_ = |app| app.set_foreground(false);
    for (name, drop_them) in [("lock", lock), ("background", background)] {
        let mut app = app();
        app.update(|| announce("shown", Urgency::Polite));
        drop(app.accessibility_tree());
        app.update(|| announce("waiting", Urgency::Polite));
        let before = wipes();
        drop_them(&mut app);
        assert!(wipes() >= before + 2, "{name}: both wiped");
        assert_eq!(app.pending_announcements(), 0, "{name}");
        // The shown one's node leaves with the next update (after the paint, if one is due).
        drop(app.frame(FRAME_NS));
        assert_ne!(
            app.accessibility_urgency(),
            AccessibilityChange::None,
            "{name}"
        );
        assert!(app.take_accessibility_change());
        assert!(texts(&app.accessibility_tree()).is_empty(), "{name}");
        assert_eq!(app.next_deadline_ns(), None, "{name}: its timer cancelled");
    }
}

#[test]
fn announcement_text_is_wiped_after_the_update_and_when_dropped() {
    // Behaviour changed in the Task 4 review: a handed-over text is wiped when its node
    // leaves the tree (see the expiry test), not right after its first build.
    let mut app = app();
    app.update(|| {
        announce("first", Urgency::Polite);
        announce(String::from("second"), Urgency::Assertive);
    });
    let before = wipes();
    let update = app.accessibility_tree();
    assert_eq!(wipes(), before, "kept while shown");
    assert_eq!(texts(&update), ["first", "second"], "the tree has its own");

    // Dropped: the app goes, and every copy with it, shown or waiting.
    app.update(|| announce("third", Urgency::Polite));
    let before = wipes();
    drop(app);
    assert_eq!(wipes(), before + 3);

    // One dropped on its own.
    let before = wipes();
    drop(Announcement::new("fourth".to_owned(), Urgency::Polite));
    assert_eq!(wipes(), before + 1);
}

#[test]
fn debug_output_never_shows_the_text() {
    let a = Announcement::new("hunter2".to_owned(), Urgency::Assertive);
    let shown = format!("{a:?}");
    assert!(!shown.contains("hunter2"), "{shown}");
    assert!(
        shown.contains("Assertive") && shown.contains('7'),
        "{shown}"
    );
    let pretty = format!("{a:#?}");
    assert!(!pretty.contains("hunter2"), "{pretty}");

    let mut app = app();
    app.update(|| announce("hunter2", Urgency::Polite));
    drop(app.accessibility_tree());
    app.update(|| announce("swordfish", Urgency::Polite));
    let queue = app.update(|| format!("{:?}", announcer()));
    assert!(!queue.contains("hunter2"), "shown: {queue}");
    assert!(!queue.contains("swordfish"), "waiting: {queue}");
    assert!(queue.contains("Polite"), "{queue}");
}
