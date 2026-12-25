//! The dialog's island motion on the Poco's window (1268 by 2756 px at 3.25 px per dp, 120 Hz
//! frames, a safe area of 32 dp at the top and 24 dp at the bottom): the shape the canvas draws,
//! the content's fade, the handover to the card's own look at rest, and what can be pressed while
//! the island moves. The shape is read from the fill in the surface colour, the content from the
//! glyphs inside the card's box, the card's box from its accessibility node.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Action, NodeId, Role, TreeUpdate};
use framebind_core::testing::{self, AppCounts, InstanceData};
use framebind_core::{
    Align, App, BuildCx, Edges, Key, KeyEvent, Signal, SpringConfig, View, signal,
};
use framebind_test::{TestApp, TestAppConfig};

use super::accessibility::{act, all, labelled, tree};
use super::{
    MAX_FRAMES, NONE, bounds, button_node, first_reach_step, is_sheet, label, middle, painter,
    scrim_share, tap,
};
use crate::{Dialog, DialogMotion, button, column, dialog, row, spacer, text};

/// The Poco's window, in px, and its density.
const WIDTH_PX: u32 = 1268;
const HEIGHT_PX: u32 = 2756;
const SCALE: f32 = 3.25;
/// One 120 Hz frame, in ns.
const FRAME_NS: i64 = 8_333_333;
/// The Poco's safe area, in dp.
const SAFE_AREA: Edges = Edges {
    top: 32.0,
    end: 0.0,
    bottom: 24.0,
    start: 0.0,
};
/// The pill, in px: 120 by 36 dp, centred on the window, 8 dp below the safe area's top.
const PILL_PX: [f32; 4] = [439.0, 130.0, 829.0, 247.0];
/// The pill's corner radius in px: half its height.
const PILL_RADIUS_PX: f32 = 18.0 * SCALE;
/// The card's corner radius in px.
const CARD_RADIUS_PX: f32 = 20.0 * SCALE;
/// How long the content fades in and out, in ms.
const CONTENT_IN_MS: f32 = 200.0;
const CONTENT_OUT_MS: f32 = 150.0;
/// The part of its travel over which the shape's fill and shadow fade in.
const SHAPE_FADE_PROGRESS: f32 = 0.35;
/// The number of live elements of the delete screen with a platform dialog, as the switch to
/// the Material motion left it.
const PLATFORM_LIVE_ELEMENTS: usize = 19;

/// A box's left, top, right and bottom edges, from x, y, w and h.
fn edges(b: [f32; 4]) -> [f32; 4] {
    [b[0], b[1], b[0] + b[2], b[1] + b[3]]
}

/// What a drawn frame showed of the dialog.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    /// The last fill in the surface colour (the shape while the island moves, the card at rest):
    /// its left, top, right and bottom edges in px, its top-left radius in px, and its alpha.
    shape: Option<([f32; 4], f32, f32)>,
    /// How many fills in the surface colour are drawn.
    surfaces: usize,
    /// The most opaque scrim fill, as a share of the scrim colour's alpha.
    scrim: f32,
    /// The most opaque glyph inside the card's rest box: the content's opacity.
    content: f32,
}

/// The most opaque glyph whose centre is inside `area` (left, top, right, bottom in px).
fn glyph_alpha_in(i: &InstanceData, area: [f32; 4]) -> f32 {
    i.glyphs
        .iter()
        .filter(|g| {
            let (x, y) = (
                g.bounds[0] + g.bounds[2] / 2.0,
                g.bounds[1] + g.bounds[3] / 2.0,
            );
            x > area[0] && x < area[2] && y > area[1] && y < area[3]
        })
        .map(|g| g.color[3])
        .fold(0.0, f32::max)
}

impl Drawn {
    fn of(i: &InstanceData, card: [f32; 4], dark: bool) -> Drawn {
        let surfaces: Vec<_> = i.quads.iter().filter(|q| is_sheet(&q.fill, dark)).collect();
        Drawn {
            shape: surfaces
                .last()
                .map(|q| (edges(q.bounds), q.radii[0], q.fill[3])),
            surfaces: surfaces.len(),
            scrim: scrim_share(i.quads.iter().map(|q| q.fill), dark),
            content: glyph_alpha_in(i, card),
        }
    }

    fn shape(&self) -> [f32; 4] {
        self.shape.expect("a shape").0
    }
}

/// The delete screen and what its tests read.
struct Fixture {
    app: App,
    open: Signal<bool>,
    deleted: Rc<Cell<u32>>,
    behind: Rc<Cell<u32>>,
    builds: Rc<Cell<u32>>,
    ns: i64,
    dark: bool,
}

/// What the screen hands its test once built.
type Out = Rc<RefCell<Option<Signal<bool>>>>;

/// The delete dialog with `motion`, and `spring` for the island when given; a Delete adds one
/// to `deleted`.
fn delete_dialog(
    open: Signal<bool>,
    deleted: &Rc<Cell<u32>>,
    motion: DialogMotion,
    spring: Option<SpringConfig>,
) -> Dialog {
    let d = Rc::clone(deleted);
    let dialog = dialog(
        open,
        label("Delete note?"),
        text(label("It cannot be undone.")),
    )
    .button(label("Cancel"), || {})
    .button(label("Delete"), move || d.set(d.get() + 1))
    .motion(motion);
    match spring {
        Some(spring) => dialog.island_spring(spring),
        None => dialog,
    }
}

/// A screen with "Behind" and "Open" buttons and the delete dialog, on the Poco's window.
fn fixture_with(motion: DialogMotion, animated: bool) -> Fixture {
    fixture_in(motion, animated, SAFE_AREA)
}

/// [`fixture_with`] with `safe_area` in place of the Poco's.
fn fixture_in(motion: DialogMotion, animated: bool, safe_area: Edges) -> Fixture {
    fixture_on(motion, None, animated, safe_area)
}

/// [`fixture_in`] with `spring` set on the dialog when given.
fn fixture_on(
    motion: DialogMotion,
    spring: Option<SpringConfig>,
    animated: bool,
    safe_area: Edges,
) -> Fixture {
    let counter = || Rc::new(Cell::new(0_u32));
    let (deleted, behind, builds) = (counter(), counter(), counter());
    let out: Out = Rc::default();
    let (d, b, n, o) = (
        Rc::clone(&deleted),
        Rc::clone(&behind),
        Rc::clone(&builds),
        Rc::clone(&out),
    );
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            n.set(n.get() + 1);
            let open = signal(false);
            let b = Rc::clone(&b);
            let root = column((
                button(label("Behind")).on_tap(move || b.set(b.get() + 1)),
                button(label("Open")).on_tap(move || open.set(true)),
                delete_dialog(open, &d, motion, spring).animated(animated),
            ))
            .grow(1.0)
            .build(cx);
            *o.borrow_mut() = Some(open);
            root
        }
    });
    app.set_viewport(WIDTH_PX, HEIGHT_PX, SCALE);
    app.set_safe_area(safe_area);
    app.frame(0).expect("first frame");
    let open = out.borrow_mut().take().expect("built");
    Fixture {
        app,
        open,
        deleted,
        behind,
        builds,
        ns: 0,
        dark: false,
    }
}

fn fixture(motion: DialogMotion) -> Fixture {
    fixture_with(motion, true)
}

/// The card's box at rest, in px (left, top, right, bottom), from a dialog opened in one frame.
fn rest_card() -> [f32; 4] {
    rest_card_in(SAFE_AREA).0
}

/// The card's box at rest in `safe_area`, in px, and the centre of its Delete button.
fn rest_card_in(safe_area: Edges) -> ([f32; 4], (f32, f32)) {
    let mut f = fixture_in(DialogMotion::Island, false, safe_area);
    f.set_open(true);
    f.frame();
    let card = f.node(Role::Dialog, "Delete note?");
    (card, f.centre(Role::Button, "Delete"))
}

impl Fixture {
    fn set_open(&mut self, open: bool) {
        let o = self.open;
        self.app.update(move || o.set(open));
    }

    fn is_open(&mut self) -> bool {
        let o = self.open;
        self.app.update(move || o.get_untracked())
    }

    /// Draws the next 120 Hz frame; its instances, or `None` when it draws nothing.
    fn frame(&mut self) -> Option<InstanceData> {
        self.ns += FRAME_NS;
        let out = self.app.frame(self.ns)?;
        Some(testing::instances(&out.scene))
    }

    /// Draws 120 Hz frames until one is not drawn (or `max` were), and says what each showed.
    fn play(&mut self, card: [f32; 4], max: usize) -> Vec<Drawn> {
        let dark = self.dark;
        (0..max)
            .map_while(|_| self.frame())
            .map(|i| Drawn::of(&i, card, dark))
            .collect()
    }

    /// Draws frames until the content shows; returns them.
    fn play_until_content(&mut self, card: [f32; 4]) -> Vec<Drawn> {
        let mut run = Vec::new();
        while run.last().is_none_or(|d: &Drawn| d.content == 0.0) {
            let i = self
                .frame()
                .expect("the enter runs until the content shows");
            run.push(Drawn::of(&i, card, self.dark));
            assert!(run.len() < 60, "the content shows within half a second");
        }
        run
    }

    /// Draws a frame of what is there now, even when nothing changed.
    fn repainted(&mut self) -> InstanceData {
        self.app.repaint_all();
        self.frame().expect("drawn")
    }

    /// The bounds in px of the node named `name` of role `role`: left, top, right, bottom.
    fn node(&mut self, role: Role, name: &str) -> [f32; 4] {
        let u = tree(&mut self.app);
        node_px(&u, labelled(&u, role, name).0)
    }

    /// The centre of the node named `name` of role `role`, in px.
    fn centre(&mut self, role: Role, name: &str) -> (f32, f32) {
        let u = tree(&mut self.app);
        let (x, y) = middle(bounds(&u, labelled(&u, role, name).0));
        (x * SCALE, y * SCALE)
    }

    /// Taps "Open", which opens the dialog from a pointer handler.
    fn open_by_tap(&mut self) {
        let at = self.centre(Role::Button, "Open");
        tap(&mut self.app, at.0, at.1);
        assert!(self.is_open(), "Open opened it");
    }

    fn key(&mut self, key: Key) {
        self.app.key_event(KeyEvent::new(key, NONE));
    }
}

/// Node `id`'s bounds in px (a node's bounds are in dp): left, top, right, bottom.
fn node_px(u: &TreeUpdate, id: NodeId) -> [f32; 4] {
    let b = bounds(u, id);
    [b.x0, b.y0, b.x1, b.y1].map(|v| v as f32 * SCALE)
}

/// Whether node `id` is disabled.
fn is_disabled(u: &TreeUpdate, id: NodeId) -> bool {
    u.nodes
        .iter()
        .any(|(n, node)| *n == id && node.is_disabled())
}

/// Whether the corner points of `inner` lie inside the rounded box `outer` with `radius`.
fn inside_rounded(inner: [f32; 4], outer: [f32; 4], radius: f32) -> bool {
    let corners = [
        (inner[0], inner[1]),
        (inner[2], inner[1]),
        (inner[2], inner[3]),
        (inner[0], inner[3]),
    ];
    corners.iter().all(|&(x, y)| {
        let cx = x.clamp(outer[0] + radius, outer[2] - radius);
        let cy = y.clamp(outer[1] + radius, outer[3] - radius);
        let inside_box = x >= outer[0] && x <= outer[2] && y >= outer[1] && y <= outer[3];
        inside_box && ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() <= radius + 0.01
    })
}

/// The box of every glyph inside `card` (left, top, right, bottom in px) drawn with alpha.
fn content_glyphs(i: &InstanceData, card: [f32; 4]) -> Vec<[f32; 4]> {
    i.glyphs
        .iter()
        .filter(|g| g.color[3] > 0.0)
        .map(|g| edges(g.bounds))
        .filter(|g| g[0] >= card[0] && g[2] <= card[2] && g[1] >= card[1] && g[3] <= card[3])
        .collect()
}

/// Asserts that two boxes in px differ by at most `tolerance` on every edge.
fn assert_near(a: [f32; 4], b: [f32; 4], tolerance: f32, what: &str) {
    let most = (0..4).map(|i| (a[i] - b[i]).abs()).fold(0.0, f32::max);
    assert!(
        most <= tolerance,
        "{what}: {a:?} and {b:?} differ by {most} px"
    );
}

#[test]
fn the_enter_grows_a_pill_into_the_card() {
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.set_open(true);
    let run = f.play(card, MAX_FRAMES);
    for d in &run[..run.len() - 1] {
        assert!(d.surfaces <= 1, "only the shape, no card fill: {d:?}");
    }
    let shapes: Vec<_> = run.iter().filter_map(|d| d.shape).collect();
    let (first, radius, _) = shapes[0];
    for i in 0..4 {
        let travel = (card[i] - PILL_PX[i]).abs();
        let moved = (first[i] - PILL_PX[i]).abs();
        assert!(
            moved <= 0.05 * travel + 0.5,
            "starts at the pill: {first:?}"
        );
    }
    // The overlay radius (20 dp) is larger than the pill's (18 dp), so the corner opens as the
    // shape grows.
    assert!(
        (PILL_RADIUS_PX..CARD_RADIUS_PX).contains(&radius),
        "{radius}"
    );
    let reach = shapes
        .iter()
        .position(|s| s.0[3] >= card[3] - 0.5)
        .expect("the shape reaches the card");
    for w in shapes[..=reach].windows(2) {
        let (a, b) = (w[0].0, w[1].0);
        assert!(
            b[2] - b[0] >= a[2] - a[0] && b[3] - b[1] >= a[3] - a[1],
            "grows: {w:?}"
        );
    }
    let (last, last_radius, alpha) = *shapes.last().expect("a shape");
    assert_near(last, card, 0.01, "it ends on the card");
    assert_eq!((last_radius, alpha), (CARD_RADIUS_PX, 1.0));
}

/// Opens the delete dialog of `f` in one frame, plays its enter and returns what each frame drew.
fn enter_run(motion: DialogMotion, spring: Option<SpringConfig>) -> Vec<Drawn> {
    let card = rest_card();
    let mut f = fixture_on(motion, spring, true, SAFE_AREA);
    f.set_open(true);
    f.play(card, MAX_FRAMES)
}

/// The index of the first frame of `run` whose shape reaches the card's bottom edge.
fn reach_frame(run: &[Drawn]) -> usize {
    let card = rest_card();
    let reached = |d: &Drawn| d.shape.is_some_and(|s| s.0[3] >= card[3] - 0.5);
    run.iter()
        .position(reached)
        .expect("the shape reaches the card")
}

#[test]
fn the_shape_fades_over_a_third_of_travel() {
    let card = rest_card();
    let run = enter_run(DialogMotion::Island, None);
    let travel = card[3] - PILL_PX[3];
    let mut checked = (0, 0);
    for d in &run {
        let Some((shape, _, alpha)) = d.shape else {
            continue;
        };
        let progress = (shape[3] - PILL_PX[3]) / travel;
        if progress > 1.0 {
            break;
        }
        let want = (progress / SHAPE_FADE_PROGRESS).clamp(0.0, 1.0);
        assert!((alpha - want).abs() < 0.02, "{progress}: {alpha}, {want}");
        match alpha {
            a if a < 1.0 && progress > 0.05 => checked.0 += 1,
            a if a == 1.0 && progress < 0.5 => checked.1 += 1,
            _ => {}
        }
    }
    // Several frames are partly faded beyond a tenth of the way (the old end of the fade), and
    // the first full frame comes only past a third.
    assert!(checked.0 >= 3 && checked.1 >= 1, "{checked:?}");
}

#[test]
fn the_default_spring_follows_its_closed_form() {
    let run = enter_run(DialogMotion::Island, None);
    let closed_form = first_reach_step(60.0, 0.7) as usize;
    assert_eq!(
        reach_frame(&run),
        closed_form,
        "the closed form of the spring"
    );
}

#[test]
fn island_spring_sets_the_pace_of_the_enter() {
    let reach = |spring| reach_frame(&enter_run(DialogMotion::Island, spring));
    let default = reach(None);
    assert_eq!(
        reach(Some(SpringConfig::new(60.0, 0.7))),
        default,
        "the default's own values"
    );
    let stiff = reach(Some(SpringConfig::new(300.0, 0.7)));
    let soft = reach(Some(SpringConfig::new(25.0, 0.7)));
    assert!(
        stiff < default && default < soft,
        "{stiff} {default} {soft}"
    );
    for (spring, got) in [((300.0, 0.7), stiff), ((25.0, 0.7), soft)] {
        let closed_form = first_reach_step(spring.0, spring.1) as usize;
        // The shape counts as at the card within half a pixel, which may be a frame early.
        assert!(got.abs_diff(closed_form) <= 1, "{spring:?}: {got}");
    }
}

#[test]
fn a_bad_island_spring_still_comes_to_rest() {
    let card = rest_card();
    for spring in [
        SpringConfig::new(f32::NAN, f32::NAN),
        SpringConfig::new(0.0, 0.7),
        SpringConfig::new(-5.0, -1.0),
    ] {
        let mut f = fixture_on(DialogMotion::Island, Some(spring), true, SAFE_AREA);
        f.set_open(true);
        let run = f.play(card, MAX_FRAMES);
        assert!(run.len() < MAX_FRAMES, "{spring:?}: the enter ends");
        assert_near(
            run.last().expect("frames").shape(),
            card,
            0.01,
            "at the card",
        );
        assert_eq!(f.app.next_deadline_ns(), None);
        f.set_open(false);
        let run = f.play(card, MAX_FRAMES);
        assert!(run.len() < MAX_FRAMES, "{spring:?}: the exit ends");
        assert_eq!(f.app.next_deadline_ns(), None);
    }
}

#[test]
fn the_platform_motion_ignores_the_island_spring() {
    let key = |run: Vec<Drawn>| -> Vec<(usize, f32, f32)> {
        run.iter()
            .map(|d| (d.surfaces, d.scrim, d.content))
            .collect()
    };
    let plain = key(enter_run(DialogMotion::Platform, None));
    let with = key(enter_run(
        DialogMotion::Platform,
        Some(SpringConfig::new(25.0, 0.7)),
    ));
    assert_eq!(plain, with);
}

#[test]
fn a_tap_open_draws_the_pill_at_once() {
    // Opened from a pointer handler, the first step has time behind it, before the card's
    // first layout.
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.open_by_tap();
    let run = f.play(card, 4);
    let first = run[0];
    let (pill, _, alpha) = first.shape.expect("the pill shows");
    for i in 0..4 {
        let travel = (card[i] - PILL_PX[i]).abs();
        assert!(
            (pill[i] - PILL_PX[i]).abs() <= 0.05 * travel + 0.5,
            "{pill:?}"
        );
    }
    assert!(alpha < 1.0, "still fading in: {first:?}");
    // The spring is slow at its start: the scrim is under one 8-bit step of its colour on the
    // first frame, and has grown by the fourth.
    assert!(first.scrim < 0.1, "a light scrim: {first:?}");
    assert!(run[3].scrim > first.scrim, "it grows: {run:?}");
}

#[test]
fn content_waits_for_the_gap_rule_then_fades() {
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.set_open(true);
    let mut shown = None;
    let mut run = Vec::new();
    for _ in 0..MAX_FRAMES {
        let Some(i) = f.frame() else { break };
        let d = Drawn::of(&i, card, false);
        if shown.is_none() && d.content > 0.0 {
            assert_content_inside(&i, &d, card);
            shown = Some(run.len());
        }
        run.push(d);
    }
    let first = shown.expect("the content shows");
    // The latch sets on step 46 (0.38 s), when the shape is within the gap rule; the frame
    // after it is the first to show the content.
    assert_eq!(first, 47, "the first frame that shows the content");
    assert!(run[..first].iter().all(|d| d.content == 0.0));
    // The fade starts on the step the latch sets, so the first frame that shows it is one step
    // in; it follows a decelerating quint over `CONTENT_IN_MS`.
    let fade = |t: f32| 1.0 - (1.0 - t.min(1.0)).powi(5);
    assert_curve(&run[first..], CONTENT_IN_MS, fade);
}

/// Asserts that every content glyph drawn in `i` lies inside the shape `d` shows.
fn assert_content_inside(i: &InstanceData, d: &Drawn, card: [f32; 4]) {
    let (shape, radius, _) = d.shape.expect("a shape");
    let glyphs = content_glyphs(i, card);
    assert!(
        glyphs.len() > 10,
        "the title and the buttons: {}",
        glyphs.len()
    );
    for g in glyphs {
        assert!(inside_rounded(g, shape, radius), "{g:?} outside {shape:?}");
    }
}

/// The most frames of a run of the slowest springs in these tests: 13.6 s at 120 Hz, with room.
const SLOW_RUN_FRAMES: usize = 2_500;

#[test]
fn a_swinging_spring_keeps_the_content_inside_the_shape() {
    // A damping ratio of 0.05 swings the spring far back under the card after the content has
    // latched; the shape holds at the latch's progress, so the content never leaves it.
    let (card, spring) = (rest_card(), SpringConfig::new(60.0, 0.05));
    let mut f = fixture_on(DialogMotion::Island, Some(spring), true, SAFE_AREA);
    f.set_open(true);
    let (mut held, mut checked) = (0, 0);
    for _ in 0..SLOW_RUN_FRAMES {
        let Some(i) = f.frame() else { break };
        let d = Drawn::of(&i, card, false);
        if d.surfaces > 1 || d.content == 0.0 {
            continue;
        }
        assert_content_inside(&i, &d, card);
        checked += 1;
        held += usize::from(d.content == 1.0 && d.shape()[3] < card[3] - 1.0);
    }
    assert!(checked > 100, "the content showed in {checked} frames");
    assert!(
        held > 100,
        "the shape was held short of the card in {held} frames"
    );
}

#[test]
fn no_latch_before_the_first_layout() {
    // With no top inset, a pill at the corner of a box not laid out has a gap under the gap
    // rule's threshold; a dialog opened from a pointer handler steps once before its layout.
    let area = Edges {
        top: 0.0,
        ..SAFE_AREA
    };
    let (card, delete) = rest_card_in(area);
    let mut f = fixture_in(DialogMotion::Island, true, area);
    f.open_by_tap();
    for frame in 0..4 {
        let i = f.frame().expect("the enter draws");
        let d = Drawn::of(&i, card, false);
        assert_eq!(
            d.content, 0.0,
            "frame {frame}: the content is hidden: {d:?}"
        );
        tap(&mut f.app, delete.0, delete.1);
        assert_eq!(f.deleted.get(), 0, "frame {frame}: the tap ran no action");
        let id = button_node(&mut f.app, "Delete");
        assert!(
            !act(&mut f.app, id, Action::Click),
            "frame {frame}: refused"
        );
    }
    assert_eq!(f.deleted.get(), 0, "no action ran");
    assert!(f.is_open());
    for _ in 0..60 {
        let i = f.frame().expect("the enter draws");
        let d = Drawn::of(&i, card, false);
        if d.content > 0.0 {
            assert_content_inside(&i, &d, card);
            return;
        }
    }
    panic!("the content never showed");
}

/// Asserts that frame `k` of `run` shows the content at `curve((k + 1) * frame / length_ms)`,
/// within the 8-bit alpha's step, until the curve ends.
fn assert_curve(run: &[Drawn], length_ms: f32, curve: impl Fn(f32) -> f32) {
    let frame_ms = FRAME_NS as f32 / 1e6;
    let steps = (length_ms / frame_ms).ceil() as usize;
    assert!(run.len() > steps, "the whole fade is drawn: {run:?}");
    for (k, d) in run[..=steps].iter().enumerate() {
        let want = curve((k + 1) as f32 * frame_ms / length_ms);
        assert!((d.content - want).abs() < 0.01, "frame {k}: {d:?}, {want}");
    }
}

#[test]
fn a_settled_island_draws_the_platform_rest_frame() {
    let rest = |motion| {
        let mut f = fixture(motion);
        f.set_open(true);
        f.play(rest_card(), MAX_FRAMES);
        let i = f.repainted();
        f.ns += FRAME_NS;
        assert!(f.app.frame(f.ns).is_none(), "no frame at rest");
        assert_eq!(f.app.next_deadline_ns(), None);
        i
    };
    let (platform, island) = (rest(DialogMotion::Platform), rest(DialogMotion::Island));
    assert!(!island.quads.is_empty() && !island.glyphs.is_empty());
    assert_eq!(
        format!("{:?}", island.quads),
        format!("{:?}", platform.quads)
    );
    assert_eq!(
        format!("{:?}", island.shadows),
        format!("{:?}", platform.shadows)
    );
    // By field: a glyph's `Debug` leaves its place and size out.
    let glyphs = |i: &InstanceData| -> Vec<_> {
        let drawn = i.glyphs.iter();
        drawn.map(|g| (g.bounds, g.uv, g.color, g.clip)).collect()
    };
    assert_eq!(glyphs(&island), glyphs(&platform));
    assert_eq!(island.lines.len() + island.color_glyphs.len(), 0);
    assert_eq!(platform.lines.len() + platform.color_glyphs.len(), 0);
}

/// The last fill in the surface colour and the last shadow of a frame, in px.
struct CardLook {
    bounds: [f32; 4],
    radii: [f32; 4],
    fill: [f32; 4],
    shadow_bounds: [f32; 4],
    /// The shadow's radius, blur and alpha.
    shadow: [f32; 3],
}

fn card_look(i: &InstanceData) -> CardLook {
    let q = i
        .quads
        .iter()
        .rfind(|q| is_sheet(&q.fill, false))
        .expect("a surface fill");
    let s = i.shadows.last().expect("a shadow");
    CardLook {
        bounds: q.bounds,
        radii: q.radii,
        fill: q.fill,
        shadow_bounds: s.bounds,
        shadow: [s.radius, s.blur, s.color[3]],
    }
}

#[test]
fn the_swap_frames_match_the_cards_own_quad() {
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.set_open(true);
    let mut enter = Vec::new();
    // Bounded: a motion that never ends fails here rather than hanging.
    for i in (0..MAX_FRAMES).map_while(|_| f.frame()) {
        enter.push(i);
    }
    let rest = card_look(enter.last().expect("frames"));
    // The step that settles the spring puts the shape at `p = 1` exactly and the canvas draws
    // it once more; the card takes over on the next step.
    let before = card_look(&enter[enter.len() - 2]);
    assert_near(
        before.bounds,
        rest.bounds,
        0.01,
        "the enter's last canvas frame",
    );
    assert_near(before.radii, rest.radii, 0.01, "its radii");
    assert_eq!(before.fill, rest.fill, "its fill");
    assert_near(before.shadow_bounds, rest.shadow_bounds, 0.01, "its shadow");
    assert_eq!(
        before.shadow, rest.shadow,
        "the shadow's radius, blur and alpha"
    );
    f.set_open(false);
    let first_exit = f.frame().expect("the exit draws");
    let swap = card_look(&first_exit);
    assert_near(swap.bounds, rest.bounds, 0.01, "the exit's first frame");
    assert_near(swap.radii, rest.radii, 0.01, "its radii");
    assert_eq!(swap.fill, rest.fill, "its fill");
    assert_near(swap.shadow_bounds, rest.shadow_bounds, 0.01, "its shadow");
    assert_eq!(
        swap.shadow, rest.shadow,
        "the shadow's radius, blur and alpha"
    );
    assert_eq!(Drawn::of(&first_exit, card, false).surfaces, 1, "one shape");
}

#[test]
fn a_close_fades_the_content_then_shrinks() {
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.set_open(true);
    f.play(card, MAX_FRAMES);
    let delete = f.node(Role::Button, "Delete");
    f.set_open(false);
    let mut run = Vec::new();
    // Bounded: a motion that never ends fails here rather than hanging.
    for i in (0..MAX_FRAMES).map_while(|_| f.frame()) {
        let d = Drawn::of(&i, card, false);
        if d.content > 0.0 {
            let button = glyph_alpha_in(&i, delete);
            assert!(
                (button - d.content).abs() < 0.01,
                "not dimmed: {button} {d:?}"
            );
        }
        run.push(d);
    }
    // The first step of a close has no time behind it (the close came from outside a frame),
    // then the content follows an accelerating quint over `CONTENT_OUT_MS`.
    let faded = run.iter().position(|d| d.content == 0.0).expect("faded");
    assert_curve(&run[1..], CONTENT_OUT_MS, |t| 1.0 - t.min(1.0).powi(5));
    let ms = faded as f32 * FRAME_NS as f32 / 1e6;
    assert!((ms - CONTENT_OUT_MS).abs() <= 9.0, "fades out over {ms} ms");
    for d in &run[..faded] {
        assert_near(
            d.shape(),
            card,
            0.01,
            "the shape holds while the content fades",
        );
    }
    assert!(
        run[..=faded]
            .windows(2)
            .all(|w| w[1].content <= w[0].content)
    );
    let shrink: Vec<_> = run[faded..].iter().filter_map(|d| d.shape).collect();
    assert!(shrink.len() > 5, "then it shrinks: {run:?}");
    assert!(
        shrink.windows(2).all(|w| w[1].0[3] <= w[0].0[3]),
        "{shrink:?}"
    );
    let last = run.last().expect("frames");
    assert!(last.shape.is_none() && last.scrim == 0.0 && last.content == 0.0);
    f.ns += FRAME_NS;
    assert!(f.app.frame(f.ns).is_none(), "no frame once gone");
    assert_eq!(f.app.next_deadline_ns(), None);
}

#[test]
fn accessibility_keeps_the_rest_box_and_focus() {
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.app.set_accessibility_active(true);
    f.set_open(true);
    assert_eq!(AppCounts::of(&f.app).pending_announcements, 1, "the title");
    let mut frames = 0;
    while f.frame().is_some() {
        frames += 1;
        assert!(frames < MAX_FRAMES, "the enter ends");
        let u = tree(&mut f.app);
        let (id, node) = labelled(&u, Role::Dialog, "Delete note?");
        assert_near(node_px(&u, id), card, 0.01, "the node keeps the rest box");
        assert!(node.is_modal());
        assert_eq!(u.focus, id, "the focus is on the card");
        assert_eq!(AppCounts::of(&f.app).pending_announcements, 0, "said once");
    }
    assert!(frames > 30, "a whole enter: {frames}");
}

#[test]
fn a_tap_before_the_content_does_nothing() {
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.set_open(true);
    f.play(card, 1);
    let delete = f.centre(Role::Button, "Delete");
    f.play(card, 3);
    tap(&mut f.app, delete.0, delete.1);
    assert_eq!(f.deleted.get(), 0, "the shield takes it");
    assert!(f.is_open(), "and nothing closed");
    f.play_until_content(card);
    tap(&mut f.app, delete.0, delete.1);
    assert_eq!(f.deleted.get(), 1, "once it shows, the button runs");
    assert!(!f.is_open());
}

#[test]
fn actions_refuse_keys_and_clicks_before_the_latch() {
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.set_open(true);
    f.play(card, 4);
    let (delete, cancel) = (
        button_node(&mut f.app, "Delete"),
        button_node(&mut f.app, "Cancel"),
    );
    let u = tree(&mut f.app);
    for id in [delete, cancel] {
        assert!(is_disabled(&u, id));
    }
    for _ in 0..6 {
        f.key(Key::Tab);
        let at = tree(&mut f.app).focus;
        assert!(at != delete && at != cancel, "out of the focus order");
    }
    f.key(Key::Enter);
    assert!(!act(&mut f.app, delete, Action::Click), "refused");
    assert_eq!(f.deleted.get(), 0);
    assert!(f.is_open(), "Cancel did not run either");
}

#[test]
fn actions_take_keys_and_clicks_after_the_latch() {
    let card = rest_card();
    for by_key in [true, false] {
        let mut f = fixture(DialogMotion::Island);
        f.set_open(true);
        f.play_until_content(card);
        let delete = button_node(&mut f.app, "Delete");
        assert!(f.frame().is_some(), "still moving: before the enter ended");
        if by_key {
            for _ in 0..6 {
                if tree(&mut f.app).focus == delete {
                    break;
                }
                f.key(Key::Tab);
            }
            assert_eq!(tree(&mut f.app).focus, delete, "Tab reaches it");
            f.key(Key::Enter);
        } else {
            assert!(act(&mut f.app, delete, Action::Click), "a click runs it");
        }
        assert_eq!(f.deleted.get(), 1, "by key: {by_key}");
    }
}

/// The largest move of any edge of the shape between two frames of a plain enter, in px.
fn largest_enter_step(card: [f32; 4]) -> f32 {
    let mut f = fixture(DialogMotion::Island);
    f.set_open(true);
    let shapes: Vec<_> = f
        .play(card, MAX_FRAMES)
        .iter()
        .filter_map(|d| d.shape)
        .collect();
    shapes
        .windows(2)
        .flat_map(|w| (0..4).map(move |i| (w[1].0[i] - w[0].0[i]).abs()))
        .fold(0.0, f32::max)
}

#[test]
fn a_scrim_tap_in_the_enter_turns_round() {
    let card = rest_card();
    let most = largest_enter_step(card);
    for after_content in [false, true] {
        let mut f = fixture(DialogMotion::Island);
        f.set_open(true);
        let mut run = if after_content {
            let mut run = f.play_until_content(card);
            run.extend(f.play(card, 6));
            run
        } else {
            f.play(card, 4)
        };
        let turned = run.len();
        tap(&mut f.app, 2.0 * SCALE, HEIGHT_PX as f32 / 2.0);
        assert!(!f.is_open(), "the scrim closed it");
        run.extend(f.play(card, MAX_FRAMES));
        // The two frames round the turn move no more than a frame of the enter at its fastest;
        // a turn that restarts from the card or the pill moves hundreds of px.
        for w in run[turned - 1..=turned + 1].windows(2) {
            let (a, b) = (w[0].shape(), w[1].shape());
            let moved = (0..4).map(|i| (b[i] - a[i]).abs()).fold(0.0, f32::max);
            assert!(
                moved <= most,
                "{after_content}: a jump of {moved} px: {w:?}"
            );
        }
        let next = run[turned].content;
        assert_eq!(next > 0.0, after_content, "content only when it showed");
        let last = run.last().expect("frames");
        assert!(last.shape.is_none() && last.scrim == 0.0, "gone: {last:?}");
    }
}

#[test]
fn a_tap_in_the_exit_reaches_the_page() {
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    let behind = f.centre(Role::Button, "Behind");
    f.set_open(true);
    f.play(card, MAX_FRAMES);
    let delete = f.centre(Role::Button, "Delete");
    f.set_open(false);
    let during = f.play(card, 3);
    assert!(during[2].shape.is_some(), "still on screen");
    tap(&mut f.app, delete.0, delete.1);
    assert_eq!(f.deleted.get(), 0, "the leaving card takes no action");
    tap(&mut f.app, behind.0, behind.1);
    assert_eq!(f.behind.get(), 1, "the page takes it");
    f.play(card, MAX_FRAMES);
}

#[test]
fn reduce_motion_and_animated_off_take_one_frame() {
    let card = rest_card();
    for (reduce, animated) in [(true, true), (false, false)] {
        let mut f = fixture_with(DialogMotion::Island, animated);
        f.app.set_reduce_motion(reduce);
        f.set_open(true);
        let open = f.play(card, MAX_FRAMES);
        assert_eq!(open.len(), 1, "one frame: {open:?}");
        assert_near(open[0].shape(), card, 0.0, "the card at once, no pill");
        assert_eq!(
            (open[0].scrim, open[0].content),
            (1.0, 1.0),
            "no part scrim"
        );
        f.set_open(false);
        let closed = f.play(card, MAX_FRAMES);
        assert_eq!(closed.len(), 1, "one frame: {closed:?}");
        assert!(closed[0].shape.is_none() && closed[0].scrim == 0.0);
    }
}

#[test]
fn power_saving_changes_nothing() {
    let card = rest_card();
    let runs = [false, true].map(|saving| {
        let mut f = fixture(DialogMotion::Island);
        f.app.set_power_saving(saving);
        f.set_open(true);
        let mut run = f.play(card, MAX_FRAMES);
        f.set_open(false);
        run.extend(f.play(card, MAX_FRAMES));
        format!("{run:?}")
    });
    assert_eq!(runs[0], runs[1]);
}

/// An app on the Poco's window whose root is `page`, built round a closed dialog's `open`.
fn page_app<V: View + 'static>(
    page: impl FnOnce(Signal<bool>) -> V + 'static,
) -> (App, Signal<bool>) {
    let out: Out = Rc::default();
    let o = Rc::clone(&out);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let open = signal(false);
            *o.borrow_mut() = Some(open);
            page(open).build(cx)
        }
    });
    app.set_viewport(WIDTH_PX, HEIGHT_PX, SCALE);
    app.set_safe_area(SAFE_AREA);
    app.frame(0).expect("first frame");
    let open = out.borrow_mut().take().expect("built");
    (app, open)
}

/// Taps the centre of the button named `name`; the tap is in px, the node's bounds in dp.
fn tap_button(app: &mut App, name: &str) {
    let u = tree(app);
    let (x, y) = middle(bounds(&u, labelled(&u, Role::Button, name).0));
    tap(app, x * SCALE, y * SCALE);
}

/// Draws 120 Hz frames from `*ns` until one is not drawn, at most `max`.
fn run_to_rest(app: &mut App, ns: &mut i64, max: usize) {
    for _ in 0..max {
        *ns += FRAME_NS;
        if app.frame(*ns).is_none() {
            return;
        }
    }
    panic!("still moving after {max} frames");
}

#[test]
fn a_body_control_waits_for_the_content() {
    let taps = Rc::new(Cell::new(0));
    let t = Rc::clone(&taps);
    let (mut app, open) = page_app(move |open| {
        let inside = button(label("Inside")).on_tap(move || t.set(t.get() + 1));
        let body = dialog(open, label("Body"), inside).button(label("Close"), || {});
        column((body.motion(DialogMotion::Island),)).grow(1.0)
    });
    app.update(|| open.set(true));
    let mut ns = 0;
    for _ in 0..4 {
        ns += FRAME_NS;
        app.frame(ns);
    }
    tap_button(&mut app, "Inside");
    assert_eq!(
        taps.get(),
        0,
        "the shield takes it before the content shows"
    );
    run_to_rest(&mut app, &mut ns, MAX_FRAMES);
    tap_button(&mut app, "Inside");
    assert_eq!(taps.get(), 1, "once shown, the body takes it");
}

#[test]
fn a_zero_width_card_still_comes_to_rest() {
    // A window narrower than the card's two 16 dp margins lays the card out 0 dp wide.
    let (mut app, open) = page_app(|open| {
        let narrow = dialog(open, label("Narrow"), text(label("Body")));
        column((narrow.motion(DialogMotion::Island),)).grow(1.0)
    });
    app.set_viewport(60, HEIGHT_PX, SCALE);
    let mut ns = 0;
    run_to_rest(&mut app, &mut ns, 10);
    app.update(|| open.set(true));
    run_to_rest(&mut app, &mut ns, 200);
    app.update(|| open.set(false));
    run_to_rest(&mut app, &mut ns, 200);
    assert_eq!(app.next_deadline_ns(), None);
}

/// A close between the content's full fade in (frame 55 at 120 Hz) and the handover (frame
/// 137), while the shape still settles under a shown content, fades the content out from 1 with
/// the shape held, then shrinks the shape to the pill and ends.
#[test]
fn a_close_while_settling_fades_then_shrinks() {
    const CLOSE_FRAME: usize = 70;
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.set_open(true);
    let enter = f.play(card, CLOSE_FRAME);
    assert_eq!(enter.len(), CLOSE_FRAME, "the enter still runs");
    assert_eq!(enter[CLOSE_FRAME - 1].content, 1.0, "the content shows");
    f.set_open(false);
    let run = f.play(card, MAX_FRAMES);
    assert!(run.len() < MAX_FRAMES, "the exit ends");
    let faded = run.iter().position(|d| d.content == 0.0).expect("faded");
    let ms = faded as f32 * FRAME_NS as f32 / 1e6;
    assert!((ms - CONTENT_OUT_MS).abs() <= 9.0, "fades out over {ms} ms");
    assert!(
        run[..=faded]
            .windows(2)
            .all(|w| w[1].content <= w[0].content)
    );
    // The spring still settles while the content fades: the shape stays within the overshoot's
    // 12 dp of the card.
    for d in &run[..faded] {
        assert_near(d.shape(), card, 12.0 * SCALE, "the shape holds");
    }
    let shrink: Vec<_> = run[faded..].iter().filter_map(|d| d.shape).collect();
    assert!(shrink.len() > 5, "then it shrinks: {run:?}");
    assert!(shrink.windows(2).all(|w| w[1].0[3] <= w[0].0[3]));
    let last = run.last().expect("frames");
    assert!(last.shape.is_none() && last.scrim == 0.0 && last.content == 0.0);
    assert_eq!(f.app.next_deadline_ns(), None);
}

#[test]
fn a_zero_size_window_still_comes_to_rest() {
    // A window of 0 by 0 has no box to judge the motion by.
    let slot = Rc::new(Cell::new(None));
    let in_root = Rc::clone(&slot);
    let mut app = TestApp::new(move || {
        let open = signal(false);
        in_root.set(Some(open));
        let boxed = dialog(open, label("Boxed"), text(label("Body"))).motion(DialogMotion::Island);
        column((row((boxed,)),)).align(Align::Start)
    });
    let open = slot.get().expect("built");
    app.app_mut().set_viewport(0, 0, 1.0);
    for shown in [true, false] {
        app.update(|| open.set(shown));
        let drawn = (0..MAX_FRAMES).take_while(|_| app.frame()).count();
        assert!(drawn < MAX_FRAMES, "open {shown}: the motion ends");
        app.assert_at_rest();
    }
}

#[test]
fn a_moving_island_dims_the_whole_window() {
    // The dialog is built in a page with 40 dp at its sides and 60 dp above and below.
    let slot = Rc::new(Cell::new(None));
    let in_root = Rc::clone(&slot);
    let mut app = TestApp::new(move || {
        let open = signal(false);
        in_root.set(Some(open));
        let boxed = dialog(open, label("Boxed"), text(label("Body"))).motion(DialogMotion::Island);
        column((column((boxed,)).grow(1.0),))
            .grow(1.0)
            .padding_xy(40.0, 60.0)
    });
    let open = slot.get().expect("built");
    let (width, height) = {
        let size = TestAppConfig::default();
        (size.width_px as f32, size.height_px as f32)
    };
    app.update(|| open.set(true));
    let mut frames = 0;
    while app.frame() {
        frames += 1;
        assert!(frames < MAX_FRAMES, "it comes to rest");
        let quads = testing::instances(app.scene()).quads;
        // The first frames have no box to draw in yet.
        assert!(
            frames < 3 || quads.iter().any(|q| q.bounds == [0.0, 0.0, width, height]),
            "frame {frames}: the scrim covers the window"
        );
    }
    assert!(frames > 10, "it moved: {frames}");
}

#[test]
fn a_finished_exit_leaves_the_page_free() {
    let taps = Rc::new(Cell::new(0));
    let t = Rc::clone(&taps);
    let (mut app, open) = page_app(move |open| {
        let under = button(label("Under")).on_tap(move || t.set(t.get() + 1));
        let over = dialog(open, label("Over"), text(label("Over the page.")));
        column((spacer(), under, spacer(), over.motion(DialogMotion::Island))).grow(1.0)
    });
    let at = {
        let u = tree(&mut app);
        let (x, y) = middle(bounds(&u, labelled(&u, Role::Button, "Under").0));
        (x * SCALE, y * SCALE)
    };
    app.update(|| open.set(true));
    let mut ns = 0;
    run_to_rest(&mut app, &mut ns, MAX_FRAMES);
    let u = tree(&mut app);
    let card = node_px(&u, labelled(&u, Role::Dialog, "Over").0);
    assert!(at.0 > card[0] && at.0 < card[2] && at.1 > card[1] && at.1 < card[3]);
    app.update(|| open.set(false));
    for _ in 0..3 {
        ns += FRAME_NS;
        app.frame(ns);
    }
    tap(&mut app, at.0, at.1);
    assert_eq!(taps.get(), 0, "the leaving card takes it");
    run_to_rest(&mut app, &mut ns, MAX_FRAMES);
    tap(&mut app, at.0, at.1);
    assert_eq!(taps.get(), 1, "once gone, the page takes it");
}

/// The `open` signals of the two chained dialogs, handed out by their build.
type Opens = Rc<RefCell<Option<(Signal<bool>, Signal<bool>)>>>;

/// Two island dialogs: "First" with a "Chain" action that opens "Next", built in either order.
fn chained_app(next_first: bool) -> (App, Signal<bool>, Signal<bool>) {
    let out: Opens = Rc::default();
    let o = Rc::clone(&out);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let (first, second) = (signal(false), signal(false));
            let next = dialog(second, label("Next"), text(label("The second one.")))
                .button(label("Done"), || {})
                .motion(DialogMotion::Island);
            let opener = dialog(first, label("First"), text(label("The first one.")))
                .button(label("Chain"), move || second.set(true))
                .motion(DialogMotion::Island);
            let (a, b) = if next_first {
                (next, opener)
            } else {
                (opener, next)
            };
            let root = column((a, b)).grow(1.0).build(cx);
            *o.borrow_mut() = Some((first, second));
            root
        }
    });
    app.set_viewport(WIDTH_PX, HEIGHT_PX, SCALE);
    app.set_safe_area(SAFE_AREA);
    app.frame(0).expect("first frame");
    let (first, second) = out.borrow_mut().take().expect("built");
    (app, first, second)
}

#[test]
fn a_chained_island_ends_the_openers_exit() {
    for next_first in [true, false] {
        let (mut app, first, second) = chained_app(next_first);
        let mut ns = 0;
        app.update(|| first.set(true));
        for _ in 0..MAX_FRAMES {
            ns += FRAME_NS;
            app.frame(ns);
        }
        app.update(|| {
            first.set(false);
            second.set(true);
        });
        ns += FRAME_NS;
        let i = testing::instances(&app.frame(ns).expect("drawn").scene);
        let d = Drawn::of(&i, [0.0; 4], false);
        assert!(d.surfaces <= 1, "{next_first}: one shape at most: {d:?}");
        assert!(
            d.scrim < 0.5,
            "{next_first}: the first no longer dims: {d:?}"
        );
        if let Some((shape, _, _)) = d.shape {
            assert!(
                shape[2] - shape[0] < 0.5 * WIDTH_PX as f32,
                "the pill: {d:?}"
            );
        }
        let u = tree(&mut app);
        assert_eq!(all(&u, Role::Dialog).len(), 1, "{next_first}: one dialog");
        labelled(&u, Role::Dialog, "Next");
    }
}

#[test]
fn dark_mode_in_the_enter_repaints_without_rebuild() {
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.set_open(true);
    f.play(card, 4);
    let elements = AppCounts::of(&f.app).live_elements;
    f.app.set_system_dark(true);
    f.dark = true;
    let d = f.play(card, 1)[0];
    let (_, _, alpha) = d.shape.expect("the shape, in the dark surface colour");
    assert!(alpha > 0.0 && d.scrim > 0.0, "and the dark scrim: {d:?}");
    assert_eq!(f.builds.get(), 1, "no rebuild");
    assert_eq!(AppCounts::of(&f.app).live_elements, elements);
    let rest = f.play(card, MAX_FRAMES);
    assert_near(rest.last().expect("frames").shape(), card, 0.01, "settles");
}

#[test]
fn a_text_size_change_moves_the_target() {
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.set_open(true);
    f.play(card, 4);
    f.app.set_font_scale(1.6);
    f.app.set_font_weight_adjustment(300);
    let run = f.play(card, MAX_FRAMES);
    let grown = f.node(Role::Dialog, "Delete note?");
    assert!(
        grown[3] - grown[1] > card[3] - card[1] + 10.0,
        "a taller card: {grown:?}"
    );
    // The canvas draws the last frame before the handover, the card itself the settled one.
    let canvas = run[run.len() - 2].shape();
    assert_near(canvas, grown, 0.01, "the shape's last frame is on it");
    assert_near(
        run.last().expect("frames").shape(),
        grown,
        0.01,
        "rests on it",
    );
    assert_eq!(f.builds.get(), 1, "no rebuild");
}

/// Asserts that the actions are at least the control height (44 dp) tall.
fn assert_targets(f: &mut Fixture) {
    for name in ["Cancel", "Delete"] {
        let b = f.node(Role::Button, name);
        assert!(b[3] - b[1] >= 44.0 * SCALE - 0.01, "{name}: {b:?}");
    }
}

#[test]
fn the_content_sits_in_the_gap_rules_padding() {
    // The gap rule takes the content to be 24 dp inside the card on every side; the actions'
    // row is the card's last part and ends at its end.
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.set_open(true);
    f.play(card, MAX_FRAMES);
    let delete = f.node(Role::Button, "Delete");
    let padding = 24.0 * SCALE;
    assert!(
        (card[2] - delete[2] - padding).abs() < 0.01,
        "{card:?} {delete:?}"
    );
    assert!(
        (card[3] - delete[3] - padding).abs() < 0.01,
        "{card:?} {delete:?}"
    );
}

#[test]
fn buttons_are_control_height_once_shown() {
    let card = rest_card();
    let mut f = fixture(DialogMotion::Island);
    f.set_open(true);
    f.play_until_content(card);
    assert_targets(&mut f);
    f.play(card, MAX_FRAMES);
    assert_targets(&mut f);
}

#[test]
fn the_platform_motion_builds_no_canvas() {
    let platform = fixture(DialogMotion::Platform);
    let island = fixture(DialogMotion::Island);
    let count = |f: &Fixture| AppCounts::of(&f.app).live_elements;
    assert_eq!(
        count(&platform),
        PLATFORM_LIVE_ELEMENTS,
        "the switch's count"
    );
    assert_eq!(count(&island), PLATFORM_LIVE_ELEMENTS + 1, "one canvas");
    let mut f = platform;
    f.set_open(true);
    f.play(rest_card(), 1);
    let delete = button_node(&mut f.app, "Delete");
    assert!(!is_disabled(&tree(&mut f.app), delete));
}

/// A closed "Choose" dialog on a page, with `motion` when given and the default when not.
fn choose_page(motion: Option<DialogMotion>) -> (App, Signal<bool>) {
    page_app(move |open| {
        let chosen =
            dialog(open, label("Choose"), text(label("One of two."))).button(label("Close"), || {});
        match motion {
            Some(motion) => column((chosen.motion(motion),)).grow(1.0),
            None => column((chosen,)).grow(1.0),
        }
    })
}

/// The width, in px, of the first fill in the surface colour that an enter draws.
fn first_surface_width(motion: Option<DialogMotion>) -> f32 {
    let (mut app, open) = choose_page(motion);
    app.update(|| open.set(true));
    for frame in 1..=10 {
        let out = app.frame(frame * FRAME_NS).expect("the enter draws");
        let drawn = Drawn::of(&testing::instances(&out.scene), [0.0; 4], false);
        if let Some((edges, _, _)) = drawn.shape {
            return edges[2] - edges[0];
        }
    }
    panic!("no surface in the first ten frames");
}

#[test]
fn the_default_motion_is_the_platforms() {
    assert_eq!(DialogMotion::default(), DialogMotion::Platform);
    let live = |motion| AppCounts::of(&choose_page(motion).0).live_elements;
    let default = live(None);
    assert_eq!(live(Some(DialogMotion::Platform)), default, "no canvas");
    assert_eq!(live(Some(DialogMotion::Island)), default + 1, "one canvas");
    let pill_px = PILL_PX[2] - PILL_PX[0];
    assert!(
        first_surface_width(None) > 2.0 * pill_px,
        "a dialog with no motion call draws its card from the first frame"
    );
    assert_eq!(
        first_surface_width(None),
        first_surface_width(Some(DialogMotion::Platform))
    );
}

#[test]
fn the_island_option_draws_the_pill() {
    let pill_px = PILL_PX[2] - PILL_PX[0];
    let width = first_surface_width(Some(DialogMotion::Island));
    assert!(
        width < 1.5 * pill_px,
        "the first shape drawn is the pill: {width} px"
    );
}

#[test]
fn the_island_ends_at_the_overlay_levels_radius_shadow_and_line() {
    use super::levels::{MUTED, OVERLAY_SHADOW, PRIMARY, PROBE};
    use super::premul;
    let mut f = fixture(DialogMotion::Island);
    f.app.update(|| crate::set_look(PROBE));
    f.set_open(true);
    let mut enter = Vec::new();
    // Bounded: a motion that never ends fails here rather than hanging.
    for i in (0..MAX_FRAMES).map_while(|_| f.frame()) {
        enter.push(i);
    }
    // The step that settles the spring draws the shape once more at p = 1; the card takes over.
    let last = &enter[enter.len() - 2];
    let sheet = premul(MUTED);
    let quad = last
        .quads
        .iter()
        .rfind(|q| q.fill == sheet && q.border_width == 0.0)
        .expect("the island's shape in the sheet's fill");
    assert_near(quad.radii, [11.0 * SCALE; 4], 0.01, "the overlay radius");
    let line = last
        .quads
        .iter()
        .rfind(|q| q.border == premul(PRIMARY) && q.border_width > 0.0)
        .expect("the island's line");
    assert_eq!(line.border_width, 2.5 * SCALE);
    assert_near(line.radii, [11.0 * SCALE; 4], 0.01, "the line's radius");
    let shadow = last.shadows.last().expect("a shadow");
    assert_eq!(shadow.color, premul(OVERLAY_SHADOW.color));
    assert_eq!(
        (shadow.radius, shadow.blur),
        (11.0 * SCALE, OVERLAY_SHADOW.blur * SCALE)
    );
}
