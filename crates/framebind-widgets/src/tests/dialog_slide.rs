//! The dialog's slide: the card rises from 20 dp below its place as it fades in and goes 10 dp
//! up as it fades out, on the same progress as its opacity. The scrim never moves. The card's
//! place is read from its surface fill (where it is drawn), and from its accessibility node when
//! no fill is drawn (the first frame of an enter), which is where it is hit.

use accesskit::Role;
use framebind_core::App;

use super::accessibility::{all, labelled, tree};
use super::dialog::{actions_app_in, dialog_app_in};
use super::dialog_motion::{
    ENTER_MS, EXIT_MS, Seen, animated, fixed_dialog_app, play, settle_open, standard,
    standard_accelerate,
};
use super::{bounds, middle, tap};

/// How far below its place the card starts, in dp.
const ENTER_OFFSET_DP: f32 = 20.0;
/// How far above its place the card ends, in dp (negative is up).
const EXIT_OFFSET_DP: f32 = -10.0;
/// How far a drawn place may differ from the curve, in dp.
const TOLERANCE_DP: f32 = 0.15;
/// How far the 8-bit alpha of a fill may differ from the opacity it stands for.
const ALPHA_STEP: f32 = 0.01;

/// What one drawn frame showed of the card.
#[derive(Clone, Copy, Debug)]
struct Shown {
    /// Ms since the first frame of the run.
    at_ms: f32,
    /// The card's opacity.
    opacity: f32,
    /// How far below its place the card is drawn, in dp; `None` when it is not on screen.
    offset: Option<f32>,
}

/// The top of the card as it is hit now, when a dialog node is in the tree.
fn hit_top(app: &mut App) -> Option<f32> {
    let u = tree(app);
    let (id, _) = all(&u, Role::Dialog).into_iter().next()?;
    Some(bounds(&u, id).y0 as f32)
}

/// The height of the window every test app has, in dp (`app_at`).
const WINDOW_HEIGHT_DP: f32 = 800.0;

/// Where the card named `name` rests: centred in the window, from the height of its node. The
/// place comes from geometry, not from the motion, so a motion that ends off its place fails.
fn centred_top(app: &mut App, name: &str) -> f32 {
    let card = node_bounds(app, Role::Dialog, name);
    (WINDOW_HEIGHT_DP - (card.y1 - card.y0) as f32) / 2.0
}

/// The top of the card of the delete dialog at rest.
fn rest_top() -> f32 {
    let (mut app, d) = dialog_app_in(true, 400, true);
    app.update(|| d.open.set(true));
    app.frame(0);
    centred_top(&mut app, "Delete note?")
}

/// Draws 120 Hz frames from `*ns` on until one is not drawn (or `max` were).
fn frames(app: &mut App, ns: &mut i64, rest: f32, max: usize) -> Vec<Shown> {
    let mut out = Vec::new();
    let mut first = None;
    for _ in 0..max {
        let Some(seen) = play(app, ns, 1).pop() else {
            break;
        };
        let start = *first.get_or_insert(*ns);
        let top = seen.card_top.or_else(|| hit_top(app));
        out.push(Shown {
            at_ms: (*ns - start) as f32 / 1e6,
            opacity: seen.card,
            offset: top.map(|y| y - rest),
        });
    }
    out
}

/// The frames of `shown` that have an offset, with it.
fn offsets(shown: &[Shown]) -> Vec<f32> {
    shown.iter().filter_map(|s| s.offset).collect()
}

/// A plain enter from a closed dialog, drawn to its end.
fn enter_run() -> (Vec<Shown>, f32) {
    let rest = rest_top();
    let (mut app, d, mut ns) = animated();
    app.update(|| d.open.set(true));
    (frames(&mut app, &mut ns, rest, 60), rest)
}

/// A plain exit of an open dialog, drawn to its end.
fn exit_run() -> (Vec<Shown>, f32) {
    let rest = rest_top();
    let (mut app, d, mut ns) = animated();
    settle_open(&mut app, &d, &mut ns);
    app.update(|| d.open.set(false));
    (frames(&mut app, &mut ns, rest, 60), rest)
}

#[test]
fn enter_rises_from_twenty_dp_below_its_place() {
    let (run, _) = enter_run();
    let first = run[0].offset.expect("hit at the first frame");
    assert!((first - ENTER_OFFSET_DP).abs() < 0.01, "starts at {first}");
    assert!(run[0].opacity <= 0.01, "clear at the start: {:?}", run[0]);
    for s in &run {
        let want = ENTER_OFFSET_DP * (1.0 - standard((s.at_ms / ENTER_MS as f32).min(1.0)));
        let got = s.offset.expect("on screen");
        assert!(
            (got - want).abs() < TOLERANCE_DP,
            "at {} ms: {got}, {want}",
            s.at_ms
        );
    }
    let all = offsets(&run);
    assert!(all.windows(2).all(|w| w[1] <= w[0]), "only rises: {all:?}");
}

#[test]
fn the_enter_ends_exactly_in_place_and_opaque() {
    let (run, _) = enter_run();
    let last = run.last().expect("frames");
    assert_eq!(last.offset, Some(0.0), "in place, exactly: {last:?}");
    assert_eq!(last.opacity, 1.0, "opaque, exactly: {last:?}");
}

#[test]
fn exit_goes_ten_dp_up_from_its_place() {
    let (run, _) = exit_run();
    assert_eq!(run[0].offset, Some(0.0), "starts in place: {:?}", run[0]);
    for s in run.iter().filter(|s| s.offset.is_some()) {
        let want = EXIT_OFFSET_DP * standard_accelerate((s.at_ms / EXIT_MS as f32).min(1.0));
        let got = s.offset.expect("on screen");
        assert!(
            (got - want).abs() < TOLERANCE_DP,
            "at {} ms: {got}, {want}",
            s.at_ms
        );
    }
    let all = offsets(&run);
    assert!(all.windows(2).all(|w| w[1] <= w[0]), "only rises: {all:?}");
    let last = all.last().expect("a drawn frame");
    assert!(
        (EXIT_OFFSET_DP..-8.5).contains(last),
        "ends near -10: {last}"
    );
}

#[test]
fn the_slide_and_the_opacity_share_one_progress() {
    let (enter, _) = enter_run();
    let (exit, _) = exit_run();
    for s in enter.iter().filter(|s| s.opacity > 0.0) {
        let from_opacity = ENTER_OFFSET_DP * (1.0 - s.opacity);
        let got = s.offset.expect("on screen");
        assert!(
            (got - from_opacity).abs() < 0.3,
            "enter {s:?}: {from_opacity}"
        );
    }
    for s in exit.iter().filter(|s| s.opacity > 0.0) {
        let from_opacity = EXIT_OFFSET_DP * (1.0 - s.opacity);
        let got = s.offset.expect("on screen");
        assert!(
            (got - from_opacity).abs() < 0.3,
            "exit {s:?}: {from_opacity}"
        );
    }
}

/// The largest change of opacity and of offset between two frames of a plain enter or exit.
fn largest_steps() -> (f32, f32) {
    let (enter, _) = enter_run();
    let (exit, _) = exit_run();
    let mut most = (0.0_f32, 0.0_f32);
    for run in [enter, exit] {
        for w in run.windows(2) {
            most.0 = most.0.max((w[1].opacity - w[0].opacity).abs());
            if let (Some(a), Some(b)) = (w[0].offset, w[1].offset) {
                most.1 = most.1.max((b - a).abs());
            }
        }
    }
    assert!(most.0 > 0.05 && most.1 > 1.0, "a moving run: {most:?}");
    most
}

/// Asserts that no frame of `run` is further from the one before in opacity or offset than
/// `most`, one frame of the motion at its fastest.
fn assert_no_jump(run: &[Shown], most: (f32, f32)) {
    for w in run.windows(2) {
        let d_opacity = (w[1].opacity - w[0].opacity).abs();
        assert!(d_opacity <= most.0 + ALPHA_STEP, "opacity jumps: {w:?}");
        if let (Some(a), Some(b)) = (w[0].offset, w[1].offset) {
            assert!((b - a).abs() <= most.1 + 0.05, "offset jumps: {w:?}");
        }
    }
}

/// Asserts that the first frame after a turn is where the one before it was, give or take what
/// one frame of the new motion's start moves (a turn does not stop the ticker, so that frame has
/// a normal step behind it). A jump to the other direction's pose is 15 dp or more.
fn assert_turn_keeps_pose(before: &Shown, after: &Shown) {
    let (a, b) = (
        before.offset.expect("on screen"),
        after.offset.expect("on screen"),
    );
    assert!(
        (a - b).abs() < 0.5,
        "the offset jumps: {before:?} then {after:?}"
    );
    assert!(
        (before.opacity - after.opacity).abs() < 0.03,
        "the opacity jumps: {before:?} then {after:?}"
    );
}

#[test]
fn a_close_in_the_enter_starts_from_there() {
    let most = largest_steps();
    for turn_after in [4, 6, 12, 20] {
        let rest = rest_top();
        let (mut app, d, mut ns) = animated();
        app.update(|| d.open.set(true));
        let mut run = frames(&mut app, &mut ns, rest, turn_after);
        let turned = run.len();
        app.update(|| d.open.set(false));
        run.extend(frames(&mut app, &mut ns, rest, 60));
        if turn_after == 6 {
            let at_turn = run[turned - 1].offset.expect("on screen");
            assert!(at_turn > 5.0, "a turn part way in: {at_turn}");
        }
        assert_turn_keeps_pose(&run[turned - 1], &run[turned]);
        assert_no_jump(&run, most);
        let drawn = offsets(&run);
        assert!(
            *drawn.last().expect("frames") < 0.0,
            "it leaves upward: {drawn:?}"
        );
        assert_eq!(run.last().map(|s| s.opacity), Some(0.0), "and is gone");
    }
}

#[test]
fn an_open_in_the_exit_starts_from_there() {
    let most = largest_steps();
    for turn_after in [4, 8, 12, 16] {
        let rest = rest_top();
        let (mut app, d, mut ns) = animated();
        settle_open(&mut app, &d, &mut ns);
        app.update(|| d.open.set(false));
        let mut run = frames(&mut app, &mut ns, rest, turn_after);
        let turned = run.len();
        app.update(|| d.open.set(true));
        run.extend(frames(&mut app, &mut ns, rest, 60));
        if turn_after == 12 {
            let at_turn = run[turned - 1].offset.expect("on screen");
            assert!(at_turn < -2.0, "a turn part way out: {at_turn}");
        }
        assert_turn_keeps_pose(&run[turned - 1], &run[turned]);
        assert_no_jump(&run, most);
        let last = run.last().expect("frames");
        assert_eq!(
            (last.offset, last.opacity),
            (Some(0.0), 1.0),
            "back in place, exactly"
        );
    }
}

#[test]
fn a_turned_dialog_settles_exactly_in_place() {
    let rest = rest_top();
    let (mut app, d, mut ns) = animated();
    app.update(|| d.open.set(true));
    frames(&mut app, &mut ns, rest, 6);
    app.update(|| d.open.set(false));
    frames(&mut app, &mut ns, rest, 5);
    app.update(|| d.open.set(true));
    frames(&mut app, &mut ns, rest, 60);
    app.repaint_all();
    let seen = play(&mut app, &mut ns, 1);
    assert_eq!(seen[0].card_top, Some(rest), "in place, exactly");
    assert_eq!(seen[0].card, 1.0, "opaque, exactly");
}

#[test]
fn the_scrim_stays_and_fades_with_the_card() {
    let (mut app, d, mut ns) = animated();
    app.update(|| d.open.set(true));
    let mut seen = play(&mut app, &mut ns, 60);
    app.update(|| d.open.set(false));
    seen.extend(play(&mut app, &mut ns, 60));
    let scrims: Vec<_> = seen.iter().filter_map(|s| s.scrim_bounds).collect();
    assert!(scrims.len() > 30, "frames with a scrim: {}", scrims.len());
    assert!(
        scrims.iter().all(|b| *b == scrims[0]),
        "one place: {scrims:?}"
    );
    for s in seen.iter().filter(|s| s.card > 0.02) {
        assert!((s.scrim - s.card).abs() < 0.03, "one opacity: {s:?}");
    }
}

#[test]
fn reduce_motion_never_moves_the_card() {
    let rest = rest_top();
    let (mut app, d) = dialog_app_in(true, 400, true);
    let mut ns = 0;
    app.update(|| d.open.set(true));
    let seen = play(&mut app, &mut ns, 60);
    assert_eq!(seen.len(), 1, "one frame: {seen:?}");
    assert_eq!(seen[0].card_top, Some(rest), "open in place");
    app.update(|| d.open.set(false));
    let seen = play(&mut app, &mut ns, 60);
    assert_eq!(seen.len(), 1, "one frame: {seen:?}");
    assert_eq!(seen[0].card_top, None, "gone");
}

#[test]
fn a_card_without_its_motion_never_moves() {
    let (mut still, open) = fixed_dialog_app(true);
    still.update(|| open.set(true));
    still.frame(0);
    let rest = centred_top(&mut still, "Fixed");
    let (mut app, open) = fixed_dialog_app(false);
    let mut ns = 0;
    app.update(|| open.set(true));
    let seen = play(&mut app, &mut ns, 60);
    assert_eq!(seen.len(), 1, "one frame: {seen:?}");
    assert_eq!(
        seen[0].card_top,
        Some(rest),
        "in place from the first frame"
    );
    app.update(|| open.set(false));
    let seen = play(&mut app, &mut ns, 60);
    assert_eq!(seen.len(), 1, "one frame: {seen:?}");
    assert_eq!(seen[0].card_top, None, "gone");
}

/// The bounds of the node named `name` of role `role`, as hit now.
fn node_bounds(app: &mut App, role: Role, name: &str) -> accesskit::Rect {
    let u = tree(app);
    bounds(&u, labelled(&u, role, name).0)
}

#[test]
fn an_enter_tap_hits_the_button_as_drawn() {
    let (mut app, d, mut ns) = animated();
    let rest = {
        let (mut still, s) = dialog_app_in(true, 400, true);
        still.update(|| s.open.set(true));
        still.frame(0);
        node_bounds(&mut still, Role::Button, "Delete")
    };
    app.update(|| d.open.set(true));
    play(&mut app, &mut ns, 1);
    let drawn = node_bounds(&mut app, Role::Button, "Delete");
    assert!(
        (drawn.y0 - rest.y0 - f64::from(ENTER_OFFSET_DP)).abs() < 0.01 && drawn.x0 == rest.x0,
        "drawn {drawn:?} is 20 dp below where it is laid out {rest:?}"
    );
    // Where the button is laid out but no longer drawn: the card takes it.
    tap(&mut app, middle(rest).0, rest.y0 as f32 + 2.0);
    assert_eq!(d.deleted.get(), 0, "not on the drawn button");
    assert!(app.update(|| d.open.get_untracked()));
    let at = middle(drawn);
    tap(&mut app, at.0, at.1);
    assert_eq!(d.deleted.get(), 1, "on the drawn button");
}

#[test]
fn a_rising_card_takes_no_input() {
    let (mut app, d, mut ns) = animated();
    settle_open(&mut app, &d, &mut ns);
    let delete = middle(node_bounds(&mut app, Role::Button, "Delete"));
    app.update(|| d.open.set(false));
    let rest = rest_top();
    let seen = frames(&mut app, &mut ns, rest, 14);
    let up = seen.last().and_then(|s| s.offset).expect("drawn");
    assert!(up < -3.0 && up > EXIT_OFFSET_DP, "part way up: {up}");
    tap(&mut app, delete.0, delete.1 + up);
    assert_eq!(d.deleted.get(), 0, "the rising card takes no action");
    assert_eq!(d.behind.get(), 0, "the page is not under that point");
    play(&mut app, &mut ns, 60);
}

/// The tops of the cards drawn in `seen`.
fn tops(seen: &[Seen]) -> Vec<f32> {
    seen.iter().filter_map(|s| s.card_top).collect()
}

#[test]
fn a_chained_dialog_slides_in_by_itself() {
    for next_first in [true, false] {
        let (mut app, a) = actions_app_in(next_first);
        let mut ns = 0;
        app.update(|| a.open.set(true));
        play(&mut app, &mut ns, 60);
        app.update(|| a.open.set(false));
        play(&mut app, &mut ns, 10);
        app.update(|| a.second.set(true));
        let coming = play(&mut app, &mut ns, 60);
        assert!(coming.iter().all(|s| s.cards <= 1), "one card: {coming:?}");
        let tops = tops(&coming);
        let settled = *tops.last().expect("a card");
        for s in coming.iter().filter(|s| s.card_top.is_some()) {
            let want = ENTER_OFFSET_DP * (1.0 - standard((s.at_ms / ENTER_MS as f32).min(1.0)));
            let got = s.card_top.expect("a card") - settled;
            assert!(
                (got - want).abs() < 0.3,
                "{next_first}: {s:?}: {got}, {want}"
            );
        }
        assert!(
            tops.windows(2).all(|w| w[1] <= w[0]),
            "only rises: {tops:?}"
        );
    }
}

#[test]
fn dark_mode_and_font_scale_keep_the_slide() {
    for (dark, font_scale) in [(true, 1.0), (false, 2.0)] {
        let (mut app, d) = dialog_app_in(true, 400, false);
        app.set_system_dark(dark);
        app.set_font_scale(font_scale);
        app.update(|| d.open.set(true));
        let mut ns = 0;
        play(&mut app, &mut ns, 1);
        let drawn = node_bounds(&mut app, Role::Dialog, "Delete note?").y0;
        play(&mut app, &mut ns, 60);
        let rest = node_bounds(&mut app, Role::Dialog, "Delete note?").y0;
        let offset = drawn - rest;
        assert!(
            (offset - f64::from(ENTER_OFFSET_DP)).abs() < 0.01,
            "dark={dark} font scale {font_scale}: {offset}"
        );
    }
}
