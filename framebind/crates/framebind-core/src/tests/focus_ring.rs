//! The keyboard focus ring's width, offset and gap as an element's visual sets them, checked on
//! the quads the paint walk makes.

use std::cell::Cell;
use std::rc::Rc;

use framebind_render::color::Rgba;
use framebind_render::instances::QuadInstance;

use super::{FRAME_NS, lin, painter, placed};
use crate::testing;
use crate::{
    App, BuildCx, FOCUS_RING_OFFSET_DP, FOCUS_RING_WIDTH_DP, Key, KeyEvent, MAX_FOCUS_RING_DP,
    Modifiers, Visual, signal,
};

const RING: Rgba = Rgba(10, 200, 30, 255);
const GAP: Rgba = Rgba(250, 250, 250, 255);

/// The box every test focuses: 100 × 60 dp at (40, 40), corners of 6 dp.
const BOX: (f32, f32, f32, f32) = (40.0, 40.0, 100.0, 60.0);

/// Where an element's ring is drawn.
#[derive(Clone, Copy)]
enum Place {
    /// In the middle of the window, with room all round for the ring.
    Free,
    /// A full-width row in a clipping holder, where the ring does not fit.
    Row,
}

fn ring_visual() -> Visual {
    Visual::default().radii([6.0; 4]).focus_ring(RING)
}

/// A window of `scale` px per dp holding a tappable element with `visual` at `place`, drawn
/// once, then focused by a Tab key.
fn focusable(visual: impl Fn() -> Visual + 'static, place: Place, scale: f32) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let holder = cx.element();
            let element = cx.element();
            match place {
                Place::Free => cx.bind_layout(holder, || placed(0.0, 0.0, 400.0, 400.0)),
                Place::Row => {
                    cx.bind_layout(holder, || placed(0.0, 0.0, 400.0, 200.0));
                    cx.bind_visual(holder, || Visual::default().clip(true));
                }
            }
            let (x, y, w, h) = match place {
                Place::Free => BOX,
                Place::Row => (0.0, 40.0, 400.0, 60.0),
            };
            cx.bind_layout(element, move || placed(x, y, w, h));
            cx.bind_visual(element, visual);
            cx.on_tap(element, || {});
            cx.set_children(holder, &[element]);
            cx.set_children(root, &[holder]);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (800.0 * scale) as u32, scale);
    app.frame(FRAME_NS).expect("the first frame");
    app
}

fn quads_of(app: &mut App, now_ns: i64) -> Vec<QuadInstance> {
    testing::instances(&app.frame(now_ns).expect("a frame").scene).quads
}

/// The quads before and after a Tab gives the element the ring.
fn before_and_after(app: &mut App) -> (Vec<QuadInstance>, Vec<QuadInstance>) {
    app.repaint_all();
    let before = quads_of(app, 2 * FRAME_NS);
    assert!(app.key_event(KeyEvent::new(Key::Tab, Modifiers::default())));
    let after = quads_of(app, 3 * FRAME_NS);
    (before, after)
}

/// The ring quads a Tab added: what the focused frame holds beyond the unfocused one.
fn added_quads(app: &mut App) -> Vec<QuadInstance> {
    let (before, after) = before_and_after(app);
    assert_eq!(
        format!("{:?}", &after[..before.len()]),
        format!("{before:?}"),
        "the box is drawn as before"
    );
    after[before.len()..].to_vec()
}

#[test]
fn default_ring_style_draws_todays_ring() {
    let mut app = focusable(ring_visual, Place::Free, 1.0);
    let added = added_quads(&mut app);
    assert_eq!(added.len(), 1, "one ring quad and no other: {added:?}");
    let ring = added[0];
    assert_eq!(ring.bounds, [36.0, 36.0, 108.0, 68.0]);
    assert_eq!(ring.border_width, 2.0);
    assert_eq!(ring.radii, [10.0; 4]);
    assert_eq!(ring.border, lin(RING));
    assert_eq!(ring.fill, [0.0; 4]);
    assert_eq!(FOCUS_RING_WIDTH_DP, 2.0);
    assert_eq!(FOCUS_RING_OFFSET_DP, 2.0);
}

#[test]
fn ring_width_and_offset_move_the_ring() {
    let visual = || ring_visual().focus_ring_width(4.0).focus_ring_offset(3.0);
    let mut app = focusable(visual, Place::Free, 1.0);
    let added = added_quads(&mut app);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].bounds, [33.0, 33.0, 114.0, 74.0]);
    assert_eq!(added[0].border_width, 4.0);
    assert_eq!(added[0].radii, [13.0; 4], "the box's 6 and 7 outside");
}

#[test]
fn ring_gap_draws_under_the_ring() {
    let visual = || {
        ring_visual()
            .focus_ring_width(2.0)
            .focus_ring_offset(3.0)
            .focus_ring_gap(GAP)
    };
    let mut app = focusable(visual, Place::Free, 1.0);
    let added = added_quads(&mut app);
    assert_eq!(added.len(), 2, "the gap, then the ring: {added:?}");
    let (gap, ring) = (added[0], added[1]);
    assert_eq!(
        gap.bounds,
        [37.0, 37.0, 106.0, 66.0],
        "the box grown by the offset"
    );
    assert_eq!(gap.border_width, 3.0, "the offset wide");
    assert_eq!(gap.border, lin(GAP));
    assert_eq!(gap.fill, [0.0; 4]);
    assert_eq!(gap.radii, [9.0; 4]);
    assert_eq!(ring.bounds, [35.0, 35.0, 110.0, 70.0]);
    assert_eq!(ring.border, lin(RING));
    assert_eq!(ring.radii, [11.0; 4]);
}

#[test]
fn inset_ring_draws_its_gap_inside() {
    let visual = || ring_visual().focus_ring_offset(3.0).focus_ring_gap(GAP);
    let mut app = focusable(visual, Place::Row, 1.0);
    let added = added_quads(&mut app);
    assert_eq!(added.len(), 2, "the gap, then the ring: {added:?}");
    let (gap, ring) = (added[0], added[1]);
    assert_eq!(
        ring.bounds,
        [0.0, 40.0, 400.0, 60.0],
        "over the box's own edge"
    );
    assert_eq!(ring.border_width, 2.0);
    assert_eq!(ring.radii, [6.0; 4]);
    assert_eq!(
        gap.bounds,
        [2.0, 42.0, 396.0, 56.0],
        "inside the ring's inner edge"
    );
    assert_eq!(gap.border_width, 3.0, "the offset wide");
    assert_eq!(gap.border, lin(GAP));
    assert_eq!(gap.radii, [4.0; 4], "the ring's inner corners");
}

#[test]
fn ring_values_are_clamped_to_the_bound() {
    let ring_for = |width: f32, offset: f32| {
        let visual = move || {
            ring_visual()
                .focus_ring_width(width)
                .focus_ring_offset(offset)
        };
        let added = added_quads(&mut focusable(visual, Place::Free, 1.0));
        assert_eq!(added.len(), 1, "width {width}, offset {offset}");
        (added[0].border_width, added[0].bounds[0])
    };
    let max = MAX_FOCUS_RING_DP;
    assert_eq!(max, 8.0);
    // The ring's left edge is the box's 40 less the offset and the width.
    assert_eq!(ring_for(100.0, 2.0), (max, 40.0 - 2.0 - max));
    assert_eq!(ring_for(2.0, 100.0), (2.0, 40.0 - max - 2.0));
    for bad in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(ring_for(bad, 2.0), (2.0, 36.0), "width {bad}");
        assert_eq!(ring_for(2.0, bad), (2.0, 36.0), "offset {bad}");
    }
}

#[test]
fn zero_ring_width_draws_no_ring_or_gap() {
    let visual = || ring_visual().focus_ring_width(0.0).focus_ring_gap(GAP);
    let mut app = focusable(visual, Place::Free, 1.0);
    assert!(added_quads(&mut app).is_empty());
}

#[test]
fn zero_ring_offset_draws_the_ring_without_a_gap() {
    let visual = || ring_visual().focus_ring_offset(0.0).focus_ring_gap(GAP);
    let mut app = focusable(visual, Place::Free, 1.0);
    let added = added_quads(&mut app);
    assert_eq!(added.len(), 1, "a gap of no width is not drawn: {added:?}");
    assert_eq!(added[0].bounds, [38.0, 38.0, 104.0, 64.0]);
}

#[test]
fn ring_and_gap_follow_the_viewport_scale() {
    let visual = || ring_visual().focus_ring_offset(3.0).focus_ring_gap(GAP);
    let mut app = focusable(visual, Place::Free, 2.0);
    let added = added_quads(&mut app);
    assert_eq!(added.len(), 2);
    assert_eq!(added[0].bounds, [74.0, 74.0, 212.0, 132.0]);
    assert_eq!(added[0].border_width, 6.0);
    assert_eq!(added[1].bounds, [70.0, 70.0, 220.0, 140.0]);
    assert_eq!(added[1].border_width, 4.0);
}

#[test]
fn ring_with_no_colour_alpha_draws_no_gap() {
    let visual = || {
        Visual::default()
            .radii([6.0; 4])
            .focus_ring(Rgba(0, 0, 0, 0))
            .focus_ring_gap(GAP)
    };
    let mut app = focusable(visual, Place::Free, 1.0);
    assert!(added_quads(&mut app).is_empty());
}

#[test]
fn bound_ring_width_repaints_without_rebuild() {
    let builds = Rc::new(Cell::new(0));
    let width = Rc::new(Cell::new(None));
    let (b, w) = (Rc::clone(&builds), Rc::clone(&width));
    let mut app = App::new(painter(), move || {
        let wide = signal(2.0_f32);
        w.set(Some(wide));
        b.set(b.get() + 1);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let element = cx.element();
            cx.bind_layout(element, || placed(BOX.0, BOX.1, BOX.2, BOX.3));
            cx.bind_visual(element, move || ring_visual().focus_ring_width(wide.get()));
            cx.on_tap(element, || {});
            cx.set_children(root, &[element]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(FRAME_NS).expect("the first frame");
    assert!(app.key_event(KeyEvent::new(Key::Tab, Modifiers::default())));
    let ring = |app: &mut App, at: i64| *quads_of(app, at).last().expect("the ring");
    assert_eq!(ring(&mut app, 2 * FRAME_NS).border_width, 2.0);
    let wide = width.get().expect("built");
    app.update(|| wide.set(5.0));
    let ring = ring(&mut app, 3 * FRAME_NS);
    assert_eq!(ring.border_width, 5.0);
    assert_eq!(ring.bounds, [33.0, 33.0, 114.0, 74.0]);
    assert_eq!(builds.get(), 1, "no rebuild");
}
