//! The dialog's opacity in Android's Material dialog motion: 220 ms in along
//! cubic-bezier(0.2, 0, 0, 1), 150 ms out along cubic-bezier(0.3, 0, 1, 1). Frames are drawn at
//! 120 Hz; the card's opacity is read from the alpha of its surface fill. The slide that goes with
//! it is tested in `dialog_slide`.

use accesskit::Role;
use framebind_core::testing;
use framebind_core::{App, BackEvent, Env, Key, KeyEvent, Signal, signal};

use super::accessibility::{all, labelled, tree};
use super::dialog::{
    DialogFixture, DialogOut, actions_app_in, buttons, dialog_app_in, dialog_screen, focused,
};
use super::{NONE, app_at, bounds, fills_at, label, middle, premul, run_frames, tap};
use crate::{Navigator, button, column, default_theme, dialog, navigator, text};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// One 120 Hz frame, in ns.
pub(super) const HZ_120_NS: i64 = 8_333_333;
/// The enter's length, in ms.
pub(super) const ENTER_MS: u32 = 220;
/// The exit's length, in ms.
pub(super) const EXIT_MS: u32 = 150;
/// How far the card's opacity may differ from the curve: the 8-bit alpha steps by 0.004.
const TOLERANCE: f32 = 0.02;
/// The frames an enter draws at 120 Hz: the first (no time behind it) and the steps to 220 ms.
const ENTER_FRAMES: usize = 28;
/// The frames an exit draws at 120 Hz: the first and 18 steps. Exact arithmetic needs a 19th
/// step; in f32, 18 steps of 8.333333 ms sum to 1.0000001, so the exit ends there.
const EXIT_FRAMES: usize = 19;

/// What a drawn frame showed of the dialog.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seen {
    /// Ms since the first frame of the run.
    pub(super) at_ms: f32,
    /// The card's opacity (0 when no card fill is drawn).
    pub(super) card: f32,
    /// The top edge in px of the last card fill drawn (`None` when none is drawn).
    pub(super) card_top: Option<f32>,
    /// How many fills in the surface colour are drawn: one per card on screen.
    pub(super) cards: usize,
    /// Whether the scrim is drawn at all.
    pub(super) scrim_drawn: bool,
    /// The most opaque scrim drawn, as a share of the whole scrim's alpha.
    pub(super) scrim: f32,
    /// The bounds of the last scrim fill drawn.
    pub(super) scrim_bounds: Option<[f32; 4]>,
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` at `x`, by a method unlike the dialog's own: the curve is
/// sampled at 20,000 points of its parameter and read between the two samples that hold `x`.
fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    const SAMPLES: usize = 20_000;
    let at = |a: f32, b: f32, t: f32| {
        3.0 * (1.0 - t).powi(2) * t * a + 3.0 * (1.0 - t) * t * t * b + t.powi(3)
    };
    let (mut before, mut after) = ((0.0, 0.0), (0.0, 0.0));
    for i in 1..=SAMPLES {
        let t = i as f32 / SAMPLES as f32;
        after = (at(x1, x2, t), at(y1, y2, t));
        if after.0 >= x {
            break;
        }
        before = after;
    }
    let share = (x - before.0) / (after.0 - before.0).max(f32::EPSILON);
    before.1 + share * (after.1 - before.1)
}

/// Android's `@interpolator/standard`: the opacity's curve in the enter.
pub(super) fn standard(t: f32) -> f32 {
    cubic_bezier(0.2, 0.0, 0.0, 1.0, t)
}

/// Android's `@interpolator/standard_accelerate`: how far the exit has gone.
pub(super) fn standard_accelerate(t: f32) -> f32 {
    cubic_bezier(0.3, 0.0, 1.0, 1.0, t)
}

/// Whether `fill` is the surface colour at some opacity above 0: a card's fill.
fn is_surface(fill: &[f32; 4]) -> bool {
    let base = premul(default_theme(false).colors.surface);
    fill[3] > 0.0 && (0..3).all(|i| (fill[i] / fill[3] - base[i]).abs() < 0.002)
}

/// The alpha of the last fill in the surface colour: how opaque the card is drawn.
fn card_opacity(fills: &[[f32; 4]]) -> f32 {
    fills
        .iter()
        .rev()
        .find(|f| is_surface(f))
        .map_or(0.0, |f| f[3])
}

/// Whether `fill` is the scrim colour at some opacity above 0, up to the scrim's own alpha.
fn is_scrim(fill: &[f32; 4]) -> bool {
    let scrim = premul(default_theme(false).colors.scrim);
    fill[3] > 0.0
        && (0..3).all(|i| (fill[i] / fill[3] - scrim[i] / scrim[3]).abs() < 0.002)
        && fill[3] <= scrim[3] + 0.002
}

/// The alpha of the most opaque scrim fill, as a share of the whole scrim's alpha (0 for none).
fn scrim_share(fills: &[[f32; 4]]) -> f32 {
    let scrim = premul(default_theme(false).colors.scrim);
    fills
        .iter()
        .filter(|f| is_scrim(f))
        .map(|f| f[3] / scrim[3])
        .fold(0.0, f32::max)
}

fn scrim_drawn(fills: &[[f32; 4]]) -> bool {
    scrim_share(fills) > 0.0
}

/// Draws 120 Hz frames from `*ns` on until one is not drawn (or `max` were), and says what each
/// drawn one showed.
pub(super) fn play(app: &mut App, ns: &mut i64, max: usize) -> Vec<Seen> {
    let mut seen = Vec::new();
    let mut first = None;
    for _ in 0..max {
        *ns += HZ_120_NS;
        let Some(frame) = app.frame(*ns) else { break };
        let instances = testing::instances(&frame.scene);
        let fills: Vec<[f32; 4]> = instances.quads.iter().map(|q| q.fill).collect();
        let start = *first.get_or_insert(*ns);
        seen.push(Seen {
            at_ms: (*ns - start) as f32 / 1e6,
            card: card_opacity(&fills),
            card_top: instances
                .quads
                .iter()
                .rev()
                .find(|q| is_surface(&q.fill))
                .map(|q| q.bounds[1]),
            cards: fills.iter().filter(|f| is_surface(f)).count(),
            scrim_drawn: scrim_drawn(&fills),
            scrim: scrim_share(&fills),
            scrim_bounds: instances
                .quads
                .iter()
                .rev()
                .find(|q| is_scrim(&q.fill))
                .map(|q| q.bounds),
        });
    }
    seen
}

/// An animated dialog app with a frame drawn, and its clock.
pub(super) fn animated() -> (App, DialogFixture, i64) {
    let (app, d) = dialog_app_in(true, 400, false);
    (app, d, 0)
}

/// Opens the dialog and lets the fade end.
pub(super) fn settle_open(app: &mut App, d: &DialogFixture, ns: &mut i64) {
    app.update(|| d.open.set(true));
    play(app, ns, 60);
}

fn expect_curve(seen: &[Seen], length_ms: f32, curve: impl Fn(f32) -> f32) {
    for s in seen {
        let t = (s.at_ms / length_ms).min(1.0);
        assert!(
            (s.card - curve(t)).abs() < TOLERANCE,
            "at {} ms the card is {}, the curve says {}",
            s.at_ms,
            s.card,
            curve(t)
        );
    }
}

#[test]
fn enter_fades_in_over_220_ms_then_rests() {
    let (mut app, d, mut ns) = animated();
    app.update(|| d.open.set(true));
    let seen = play(&mut app, &mut ns, 60);
    // The first frame steps by 0 (the open came from outside a frame), then steps of 8.3 ms.
    assert_eq!(seen.len(), ENTER_FRAMES, "frames drawn: {seen:?}");
    assert!(seen[0].card <= 0.01, "starts clear: {:?}", seen[0]);
    assert!(seen[0].scrim_drawn || seen[0].card == 0.0);
    let last = seen.last().expect("frames");
    assert!((last.at_ms - ENTER_MS as f32).abs() < 9.0, "{last:?}");
    ns += HZ_120_NS;
    assert!(app.frame(ns).is_none(), "no frame at rest");
    assert_eq!(app.next_deadline_ns(), None);
}

#[test]
fn enter_follows_the_standard_curve() {
    let (mut app, d, mut ns) = animated();
    app.update(|| d.open.set(true));
    let seen = play(&mut app, &mut ns, 60);
    expect_curve(&seen, ENTER_MS as f32, standard);
    let mid = seen.iter().find(|s| s.at_ms >= 110.0).expect("a middle");
    assert!(
        mid.card > 0.8,
        "decelerate: most of the way by half time: {mid:?}"
    );
    let settled = premul(default_theme(false).colors.surface);
    assert_eq!(card_opacity(&[settled]), 1.0);
    assert_eq!(seen.last().map(|s| s.card), Some(1.0), "ends opaque");
}

#[test]
fn the_settled_dialog_is_the_rest_look() {
    let (mut app, d, mut ns) = animated();
    settle_open(&mut app, &d, &mut ns);
    app.repaint_all();
    ns += HZ_120_NS;
    let frame = app.frame(ns).expect("drawn");
    let fills: Vec<[f32; 4]> = testing::instances(&frame.scene)
        .quads
        .iter()
        .map(|q| q.fill)
        .collect();
    let c = default_theme(false).colors;
    assert!(fills.contains(&premul(c.scrim)), "the scrim, whole");
    assert!(fills.contains(&premul(c.surface)), "the card, whole");
}

#[test]
fn exit_follows_the_standard_accelerate_curve() {
    let (mut app, d, mut ns) = animated();
    settle_open(&mut app, &d, &mut ns);
    app.update(|| d.open.set(false));
    let seen = play(&mut app, &mut ns, 60);
    expect_curve(&seen, EXIT_MS as f32, |t| 1.0 - standard_accelerate(t));
    let early = seen.iter().find(|s| s.at_ms >= 15.0).expect("early");
    assert!(
        early.card > 0.95,
        "accelerate: barely gone at 10%: {early:?}"
    );
    assert_eq!(seen.len(), EXIT_FRAMES, "frames drawn: {seen:?}");
}

#[test]
fn exit_keeps_the_dialog_drawn_until_it_ends() {
    let (mut app, d, mut ns) = animated();
    settle_open(&mut app, &d, &mut ns);
    app.update(|| d.open.set(false));
    let seen = play(&mut app, &mut ns, 60);
    let last = seen.last().expect("frames");
    assert!(seen.len() > 15, "drawn for the whole exit: {seen:?}");
    for s in &seen[..seen.len() - 1] {
        assert!(s.card > 0.0 && s.scrim_drawn, "still drawn at {s:?}");
    }
    assert_eq!(last.card, 0.0, "gone at the end: {last:?}");
    assert!(!last.scrim_drawn, "the scrim is gone too: {last:?}");
    app.repaint_all();
    ns += HZ_120_NS;
    let frame = app.frame(ns).expect("drawn");
    let fills: Vec<[f32; 4]> = testing::instances(&frame.scene)
        .quads
        .iter()
        .map(|q| q.fill)
        .collect();
    assert!(
        !scrim_drawn(&fills) && card_opacity(&fills) == 0.0,
        "removed"
    );
    assert_eq!(app.next_deadline_ns(), None);
}

#[test]
fn accessibility_is_there_from_the_first_enter_frame() {
    let (mut app, d, mut ns) = animated();
    app.update(|| d.open.set(true));
    let seen = play(&mut app, &mut ns, 1);
    assert!(
        seen[0].card <= 0.01,
        "the first frame is clear: {:?}",
        seen[0]
    );
    let u = tree(&mut app);
    let (_, node) = labelled(&u, Role::Dialog, "Delete note?");
    assert!(node.is_modal());
    assert_eq!(buttons(&u), ["Cancel", "Delete"], "nothing behind it");
}

#[test]
fn focus_and_accessibility_leave_when_the_close_starts() {
    let (mut app, d, mut ns) = animated();
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focused(&mut app, d.env), Some(d.opener));
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    play(&mut app, &mut ns, 60);
    assert_ne!(focused(&mut app, d.env), Some(d.opener), "into the dialog");
    app.update(|| d.open.set(false));
    // The fade has not run a frame: the card is still drawn, and already gone for the rest.
    assert_eq!(focused(&mut app, d.env), Some(d.opener), "back at once");
    let u = tree(&mut app);
    assert!(all(&u, Role::Dialog).is_empty(), "no dialog node");
    assert_eq!(buttons(&u), ["Behind", "Open"]);
    assert!(!app.can_go_back(), "Back is the screen's again");
    // The keyboard does not go back into the fading dialog.
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let u = tree(&mut app);
    let at = u.focus;
    let names: Vec<_> = ["Behind", "Open"]
        .iter()
        .map(|l| labelled(&u, Role::Button, l).0)
        .collect();
    assert!(names.contains(&at), "the focus stays on the page");
    let seen = play(&mut app, &mut ns, 60);
    assert!(
        seen.iter().any(|s| s.card > 0.5),
        "it kept fading meanwhile"
    );
}

#[test]
fn a_tap_in_the_exit_reaches_the_page() {
    let (mut app, d, mut ns) = animated();
    let u = tree(&mut app);
    let behind_at = middle(bounds(&u, labelled(&u, Role::Button, "Behind").0));
    settle_open(&mut app, &d, &mut ns);
    let u = tree(&mut app);
    let delete_at = middle(bounds(&u, labelled(&u, Role::Button, "Delete").0));
    app.update(|| d.open.set(false));
    let during = play(&mut app, &mut ns, 4);
    assert!(
        during[3].card > 0.9 && during[3].scrim_drawn,
        "still on screen"
    );
    tap(&mut app, delete_at.0, delete_at.1);
    assert_eq!(d.deleted.get(), 0, "the fading card takes no action");
    tap(&mut app, behind_at.0, behind_at.1);
    assert_eq!(d.behind.get(), 1, "the scrim does not catch it");
    play(&mut app, &mut ns, 60);
}

#[test]
fn a_tap_during_the_enter_reaches_the_dialog() {
    let (mut app, d, mut ns) = animated();
    app.update(|| d.open.set(true));
    play(&mut app, &mut ns, 3);
    let u = tree(&mut app);
    let delete_at = middle(bounds(&u, labelled(&u, Role::Button, "Delete").0));
    tap(&mut app, delete_at.0, delete_at.1);
    assert_eq!(
        d.deleted.get(),
        1,
        "the button works while the dialog fades in"
    );
}

#[test]
fn reopening_during_the_exit_reverses_without_a_jump() {
    let (mut app, d, mut ns) = animated();
    settle_open(&mut app, &d, &mut ns);
    app.update(|| d.open.set(false));
    let leaving = play(&mut app, &mut ns, 10);
    let before = leaving.last().expect("frames").card;
    assert!(before > 0.1 && before < 0.9, "part way out: {before}");
    app.update(|| d.open.set(true));
    let coming = play(&mut app, &mut ns, 60);
    let first = coming[0].card;
    assert!(
        (first - before).abs() < 0.15,
        "no jump: {before} then {first}"
    );
    assert!(
        coming.windows(2).all(|w| w[1].card >= w[0].card - 0.005),
        "only grows from here: {coming:?}"
    );
    assert_eq!(coming.last().map(|s| s.card), Some(1.0));
    let u = tree(&mut app);
    labelled(&u, Role::Dialog, "Delete note?");
}

#[test]
fn closing_during_the_enter_reverses_without_a_jump() {
    let (mut app, d, mut ns) = animated();
    app.update(|| d.open.set(true));
    let coming = play(&mut app, &mut ns, 6);
    let before = coming.last().expect("frames").card;
    assert!(before > 0.1 && before < 0.99, "part way in: {before}");
    app.update(|| d.open.set(false));
    let going = play(&mut app, &mut ns, 60);
    assert!(
        (going[0].card - before).abs() < 0.15,
        "{before} then {going:?}"
    );
    assert!(going.windows(2).all(|w| w[1].card <= w[0].card + 0.005));
    assert_eq!(going.last().map(|s| s.card), Some(0.0));
}

#[test]
fn reduce_motion_opens_and_closes_in_one_frame() {
    let (mut app, d, mut ns) = {
        let (app, d) = dialog_app_in(true, 400, true);
        (app, d, 0)
    };
    app.update(|| d.open.set(true));
    let seen = play(&mut app, &mut ns, 60);
    assert_eq!(seen.len(), 1, "one frame: {seen:?}");
    assert_eq!((seen[0].card, seen[0].scrim_drawn), (1.0, true));
    app.update(|| d.open.set(false));
    let seen = play(&mut app, &mut ns, 60);
    assert_eq!(seen.len(), 1, "one frame: {seen:?}");
    assert_eq!((seen[0].card, seen[0].scrim_drawn), (0.0, false));
}

#[test]
fn the_apps_override_decides_the_dialogs_motion() {
    // The system asks for animations; the app turns them off: one frame.
    let (mut app, d, mut ns) = animated();
    app.update(|| d.env.reduce_motion_override.set(Some(true)));
    app.update(|| d.open.set(true));
    let seen = play(&mut app, &mut ns, 60);
    assert_eq!(seen.len(), 1, "the override reduced it: {seen:?}");
    // The system removes animations; the app keeps them: the fade plays.
    let (mut app, d) = dialog_app_in(true, 400, true);
    let mut ns = 0;
    app.update(|| d.env.reduce_motion_override.set(Some(false)));
    app.update(|| d.open.set(true));
    let seen = play(&mut app, &mut ns, 60);
    assert!(
        seen.len() > 10,
        "the override kept the fade: {} frames",
        seen.len()
    );
    // Cleared, the system's setting decides again.
    app.update(|| d.open.set(false));
    play(&mut app, &mut ns, 60);
    app.update(|| d.env.reduce_motion_override.set(None));
    app.update(|| d.open.set(true));
    let seen = play(&mut app, &mut ns, 60);
    assert_eq!(seen.len(), 1, "back to the system's: {seen:?}");
}

#[test]
fn nothing_is_asked_at_rest_after_the_motion() {
    let (mut app, d, mut ns) = animated();
    settle_open(&mut app, &d, &mut ns);
    ns += HZ_120_NS;
    assert!(app.frame(ns).is_none(), "open, at rest");
    assert_eq!(app.next_deadline_ns(), None);
    app.update(|| d.open.set(false));
    play(&mut app, &mut ns, 60);
    ns += HZ_120_NS;
    assert!(app.frame(ns).is_none(), "closed, at rest");
    assert_eq!(app.next_deadline_ns(), None);
}

/// Draws one frame and taps the button named `name`, which has to be in the tree.
fn tap_named(app: &mut App, name: &str) {
    let u = tree(app);
    let at = middle(bounds(&u, labelled(&u, Role::Button, name).0));
    tap(app, at.0, at.1);
}

/// What the first frame after the second dialog opens shows: the first one's scrim and card
/// are gone, whichever dialog comes first in the tree.
fn assert_only_the_second_shows(seen: &Seen) {
    assert!(seen.scrim < 0.5, "the first dialog still dims: {seen:?}");
    assert!(seen.card < 0.5, "the first card is still drawn: {seen:?}");
}

#[test]
fn an_exit_ends_when_another_dialog_opens() {
    for next_first in [true, false] {
        let (mut app, a) = actions_app_in(next_first);
        let mut ns = 0;
        app.update(|| a.open.set(true));
        play(&mut app, &mut ns, 60);
        app.update(|| a.open.set(false));
        let leaving = play(&mut app, &mut ns, 4);
        assert!(leaving[3].scrim > 0.9, "the first still fades: {leaving:?}");
        app.update(|| a.second.set(true));
        let seen = play(&mut app, &mut ns, 1);
        assert_only_the_second_shows(&seen[0]);
        // The second dialog's own button takes the tap on its first frame.
        tap_named(&mut app, "Done");
        assert!(
            !app.update(|| a.second.get_untracked()),
            "{next_first}: Done"
        );
        play(&mut app, &mut ns, 60);
    }
}

#[test]
fn a_chained_dialog_ends_its_openers_exit() {
    for next_first in [true, false] {
        let (mut app, a) = actions_app_in(next_first);
        let mut ns = 0;
        app.update(|| a.open.set(true));
        play(&mut app, &mut ns, 60);
        // What the "Chain" action does: it closes the first dialog and opens the second.
        app.update(|| {
            a.open.set(false);
            a.second.set(true);
        });
        let seen = play(&mut app, &mut ns, 1);
        assert_only_the_second_shows(&seen[0]);
        let u = tree(&mut app);
        assert_eq!(all(&u, Role::Dialog).len(), 1, "{next_first}: one dialog");
        labelled(&u, Role::Dialog, "Next");
        play(&mut app, &mut ns, 60);
    }
}

/// A navigator over "Home" with the dialog screen pushed (motion on), the dialog closed: the
/// navigator, the dialog's `open` and its env.
fn pushed_dialog_app() -> (App, Navigator, Signal<bool>, Env) {
    let out: DialogOut = Rc::default();
    let nav_slot = Rc::new(Cell::new(None));
    let (o, n) = (Rc::clone(&out), Rc::clone(&nav_slot));
    let behind = Rc::new(Cell::new(0));
    let deleted = Rc::new(Cell::new(0));
    let mut app = app_at(400, 1.0, move || {
        let (nav, view) = navigator(|_| column((text(label("Home")),)));
        n.set(Some(nav));
        nav.push(move || dialog_screen(true, &behind, &deleted, &o));
        column((view,)).grow(1.0)
    });
    let nav = nav_slot.get().expect("built");
    let mut ns = 0;
    run_frames(&mut app, &mut ns, 60);
    let (env, open, _, _) = RefCell::borrow_mut(&out).take().expect("pushed");
    (app, nav, open, env)
}

/// After the screen with the dialog has gone: no scrim, no dialog node, no Back, no focus, no
/// warning, and nothing asked for.
fn assert_dialog_gone(app: &mut App, nav: Navigator, env: Env) {
    let mut ns = 10_000_000_000;
    run_frames(app, &mut ns, 120);
    assert_eq!(app.update(|| nav.depth()), 1);
    let scrim = premul(default_theme(false).colors.scrim);
    assert!(!fills_at(app, ns).contains(&scrim), "no scrim left");
    let u = tree(app);
    assert!(all(&u, Role::Dialog).is_empty(), "no dialog node");
    assert!(!app.can_go_back(), "no Back left behind");
    assert_eq!(focused(app, env), None, "the focus went with it");
    assert!(app.take_warnings().is_empty());
    app.repaint_all();
    ns += HZ_120_NS;
    app.frame(ns);
    ns += HZ_120_NS;
    assert!(app.frame(ns).is_none(), "nothing is asked for");
    assert_eq!(app.next_deadline_ns(), None);
}

#[test]
fn a_dialog_dropped_in_its_enter_leaves_no_overlay() {
    let (mut app, nav, open, env) = pushed_dialog_app();
    let mut ns = 1_000_000_000;
    app.update(|| open.set(true));
    run_frames(&mut app, &mut ns, 3);
    app.update(|| assert!(nav.pop()));
    assert_dialog_gone(&mut app, nav, env);
}

#[test]
fn a_dialog_dropped_in_its_exit_leaves_no_overlay() {
    let (mut app, nav, open, env) = pushed_dialog_app();
    let mut ns = 1_000_000_000;
    app.update(|| open.set(true));
    run_frames(&mut app, &mut ns, 20);
    app.update(|| open.set(false));
    run_frames(&mut app, &mut ns, 3);
    app.update(|| assert!(nav.pop()));
    assert_dialog_gone(&mut app, nav, env);
}

#[test]
fn back_in_the_exit_reaches_the_screen() {
    let (mut app, nav, open, _) = pushed_dialog_app();
    let mut ns = 1_000_000_000;
    app.update(|| open.set(true));
    run_frames(&mut app, &mut ns, 20);
    app.update(|| open.set(false));
    run_frames(&mut app, &mut ns, 3);
    assert!(app.can_go_back(), "the screen's Back, not the dialog's");
    assert!(app.back(BackEvent::Invoked));
    assert_eq!(app.update(|| nav.depth()), 1, "the screen went");
    run_frames(&mut app, &mut ns, 120);
}

#[test]
fn back_stays_the_apps_at_every_frame_of_a_dialog_over_a_page() {
    for frames in 0..40 {
        let (mut app, nav, open, _) = pushed_dialog_app();
        let mut ns = 1_000_000_000;
        app.update(|| open.set(true));
        for frame in 0..frames {
            assert!(app.can_go_back(), "opening, frame {frame}");
            run_frames(&mut app, &mut ns, 1);
        }
        assert!(app.back(BackEvent::Started {
            edge: framebind_core::BackEdge::None
        }));
        assert!(app.can_go_back(), "{frames} frames: after the start");
        assert!(app.back(BackEvent::Invoked), "closes the dialog");
        assert!(!app.update(|| open.get_untracked()), "{frames} frames");
        for frame in 0..40 {
            assert!(app.can_go_back(), "{frames} frames, closing, frame {frame}");
            run_frames(&mut app, &mut ns, 1);
        }
        assert_eq!(app.update(|| nav.depth()), 2, "the page stays");
        assert!(app.back(BackEvent::Invoked), "pops the page");
        assert!(!app.can_go_back(), "the root is the platform's");
    }
}

#[test]
fn back_in_the_enter_closes_and_turns_round() {
    let (mut app, d, mut ns) = animated();
    app.update(|| d.open.set(true));
    let coming = play(&mut app, &mut ns, 6);
    let before = coming.last().expect("frames").card;
    assert!(before > 0.1 && before < 0.99, "part way in: {before}");
    assert!(app.back(BackEvent::Invoked));
    assert!(!app.update(|| d.open.get_untracked()), "Back closed it");
    let going = play(&mut app, &mut ns, 60);
    assert!(
        (going[0].card - before).abs() < 0.15,
        "{before} then {going:?}"
    );
    assert!(going.windows(2).all(|w| w[1].card <= w[0].card + 0.005));
    assert_eq!(going.last().map(|s| s.card), Some(0.0));
}

#[test]
fn a_fixed_dialog_ignores_back_in_both_motions() {
    let (mut app, d) = dialog_app_in(false, 400, false);
    let mut ns = 0;
    app.update(|| d.open.set(true));
    play(&mut app, &mut ns, 4);
    assert!(app.back(BackEvent::Invoked), "taken");
    tap(&mut app, 5.0, 5.0);
    assert!(
        app.update(|| d.open.get_untracked()),
        "still open in the enter"
    );
    let rest = play(&mut app, &mut ns, 60);
    assert_eq!(
        rest.last().map(|s| s.card),
        Some(1.0),
        "it finished fading in"
    );
    app.update(|| d.open.set(false));
    play(&mut app, &mut ns, 4);
    assert!(!app.can_go_back(), "no Back is held in the exit");
    let rest = play(&mut app, &mut ns, 60);
    assert_eq!(rest.last().map(|s| s.card), Some(0.0), "and out");
    assert_eq!(
        d.deleted.get() + d.behind.get(),
        0,
        "no tap reached a button"
    );
}

/// A page with a one-button dialog whose motion is on or off as given, and its `open`.
pub(super) fn fixed_dialog_app(animated: bool) -> (App, Signal<bool>) {
    let open = Rc::new(Cell::new(None));
    let o = Rc::clone(&open);
    let app = app_at(400, 1.0, move || {
        let shown = signal(false);
        o.set(Some(shown));
        column((
            button(label("Behind")).on_tap(|| {}),
            dialog(shown, label("Fixed"), text(label("Body")))
                .button(label("Close"), || {})
                .animated(animated),
        ))
        .grow(1.0)
    });
    (app, open.get().expect("built"))
}

#[test]
fn animated_off_opens_and_closes_in_one_frame() {
    let (mut app, open) = fixed_dialog_app(false);
    let mut ns = 0;
    app.update(|| open.set(true));
    let seen = play(&mut app, &mut ns, 60);
    assert_eq!(seen.len(), 1, "one frame: {seen:?}");
    assert_eq!((seen[0].card, seen[0].scrim_drawn), (1.0, true));
    app.update(|| open.set(false));
    let seen = play(&mut app, &mut ns, 60);
    assert_eq!(seen.len(), 1, "one frame: {seen:?}");
    assert_eq!((seen[0].card, seen[0].scrim_drawn), (0.0, false));
}
