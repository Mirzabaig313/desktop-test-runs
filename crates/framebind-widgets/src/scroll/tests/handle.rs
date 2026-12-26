//! The scroll handle (`ScrollHandle`): jumps, animated scrolls and row jumps asked for by app
//! code, through a real view.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, ElementId, FlingConfig, FlingCurve, PlatformRequest, PointerPhase, Signal, View,
    signal,
};
use framebind_test::{TestApp, heap};

use super::super::physics::MAX_ANIMATED_VIEWPORTS;
use super::phase::{ACROSS_DP, Heard, flick, gap, the_host_fling, touch};
use super::{Log, list_row};
use crate::{ScrollHandle, ScrollPhase, scroll_view, virtual_list};

use ScrollPhase::{Animating, Dragging, Flinging, Idle};

/// The viewport of a `TestApp` made with the defaults: 2,400 px at 2.75 px a dp.
const VIEWPORT_DP: f32 = 2_400.0 / 2.75;

/// The heap operations of a frame in the middle of an animated scroll that builds no row: the
/// offset signal and the offset shown are written, as on a fling frame.
const ANIMATED_FRAME_OPS: u64 = 0;

/// A value the root's build hands out to the test.
type Slot<T> = Rc<Cell<Option<T>>>;

/// A view bound to a handle, its offset, what its listener heard, its taps and the rows a list
/// built.
struct Handled {
    app: TestApp,
    handle: ScrollHandle,
    offset: Signal<f32>,
    heard: Heard,
    log: Log,
    built: Rc<Cell<usize>>,
}

/// What a [`Handled`] view is built from: the handle, the offset, the listener's log, the tap
/// log and the count of rows built.
struct Parts {
    handle: ScrollHandle,
    offset: Signal<f32>,
    heard: Heard,
    log: Log,
    built: Rc<Cell<usize>>,
}

impl Parts {
    /// The listener that logs what it hears.
    fn listener(&self) -> impl FnMut(ScrollPhase) + 'static {
        let heard = self.heard.clone();
        move |p| heard.borrow_mut().push(p)
    }
}

impl Handled {
    /// The view `build` makes, built in the root's scope with a handle and an offset made there,
    /// flinging on `curve`.
    fn new<V: View + 'static>(
        curve: FlingCurve,
        build: impl FnOnce(&Parts) -> V + 'static,
    ) -> Self {
        let (heard, log, built) = (Heard::default(), Log::default(), Rc::default());
        let slot: Slot<(ScrollHandle, Signal<f32>)> = Rc::default();
        let (keep, h, l, b) = (slot.clone(), heard.clone(), log.clone(), Rc::clone(&built));
        let mut app = TestApp::new(move || {
            let (handle, offset) = (ScrollHandle::new(), signal(0.0_f32));
            keep.set(Some((handle, offset)));
            build(&Parts {
                handle,
                offset,
                heard: h,
                log: l,
                built: b,
            })
        });
        app.app_mut()
            .set_fling_config(FlingConfig::new(curve, 20.0, 8_000.0));
        let (handle, offset) = slot.get().expect("built");
        Handled {
            app,
            handle,
            offset,
            heard,
            log,
            built,
        }
    }

    /// A scroll view over `rows` rows of 100 dp, bound to the handle and listening.
    fn rows(rows: usize) -> Self {
        Handled::new(FlingCurve::Spline, move |p| {
            let rows: Vec<_> = (0..rows).map(|i| list_row(i, &p.log, false)).collect();
            scroll_view(rows)
                .offset(p.offset)
                .handle(p.handle)
                .on_phase(p.listener())
        })
    }

    /// A virtual list of `len()` empty rows `row_height` dp tall, bound to the handle and
    /// listening, counting the rows it builds.
    fn list(len: impl Fn() -> usize + 'static, row_height: f32) -> Self {
        Handled::new(FlingCurve::Spline, move |p| {
            let built = Rc::clone(&p.built);
            virtual_list(len, row_height, move |_| {
                built.set(built.get() + 1);
                |cx: &mut BuildCx| cx.element()
            })
            .offset(p.offset)
            .handle(p.handle)
            .on_phase(p.listener())
        })
    }

    fn heard(&self) -> Vec<ScrollPhase> {
        self.heard.borrow().clone()
    }

    fn offset(&mut self) -> f32 {
        let offset = self.offset;
        self.app.update(|| offset.get_untracked())
    }

    /// Calls the handle in the app's runtime, as a handler would, and flushes.
    fn call(&mut self, f: impl FnOnce(ScrollHandle)) {
        let handle = self.handle;
        self.app.update(|| f(handle));
    }

    /// The end of the scroll range, read by a jump past it, then back to the start. Clears what
    /// the listener heard (a jump at rest tells nothing).
    fn end(&mut self) -> f32 {
        self.call(|h| h.jump_to(1e9));
        let end = self.offset();
        self.call(|h| h.jump_to(0.0));
        self.app.settle();
        assert_eq!(self.heard(), [], "jumps at rest tell nothing");
        end
    }

    /// The offset after each frame until no frame is wanted (at most 600).
    fn run(&mut self) -> Vec<f32> {
        let mut offsets = Vec::new();
        for _ in 0..600 {
            let drew = self.app.frame();
            offsets.push(self.offset());
            if !drew {
                return offsets;
            }
        }
        panic!("the scroll never came to rest");
    }
}

#[test]
fn animate_to_settles_on_the_clamped_target() {
    // 3,000 dp of rows: the end is within three viewports of the start.
    let mut v = Handled::rows(30);
    let end = v.end();
    v.call(|h| h.animate_to(1e9));
    let offsets = v.run();
    assert!(offsets.len() > 5, "animated, not jumped: {offsets:?}");
    assert!(
        offsets.windows(2).all(|w| w[0] <= w[1]) && offsets.iter().all(|&o| o <= end),
        "no overshoot past the end: {offsets:?}"
    );
    assert_eq!(v.offset(), end, "it lands on the end");
    v.call(|h| h.animate_to(-500.0));
    v.app.settle();
    assert_eq!(v.offset(), 0.0, "a target before the start is the start");
}

#[test]
fn animate_to_reports_animating_then_idle() {
    let mut v = Handled::rows(30);
    v.call(|h| h.animate_to(1_000.0));
    assert_eq!(v.heard(), [Animating], "told at the call");
    v.app.settle();
    assert_eq!(v.offset(), 1_000.0);
    assert_eq!(v.heard(), [Animating, Idle]);
    v.app.assert_at_rest();
}

/// A target 9,000 rows down is jumped to three viewports short of it, then animated: the list
/// builds the rows of those viewports and of the screen it lands on, not thousands.
#[test]
fn far_target_jumps_then_animates_three_viewports() {
    let mut v = Handled::list(|| 10_000, 100.0);
    v.built.set(0);
    v.call(|h| h.animate_to_row(9_000));
    let start = v.offset();
    let expected = 900_000.0 - MAX_ANIMATED_VIEWPORTS as f32 * VIEWPORT_DP;
    assert!(
        (start - expected).abs() < 0.5,
        "jumped to three viewports short: {start}, not {expected}"
    );
    v.app.settle();
    assert_eq!(v.offset(), 900_000.0);
    assert_eq!(v.heard(), [Animating, Idle]);
    // Four viewports of 100 dp rows and the buffers either side.
    let built = v.built.get();
    assert!(built <= 50, "{built} rows built");
}

#[test]
fn reduce_motion_turns_animate_into_jump() {
    let mut v = Handled::rows(30);
    v.app.app_mut().set_reduce_motion(true);
    v.call(|h| h.animate_to(1_000.0));
    assert_eq!(v.offset(), 1_000.0, "there at once");
    // One frame paints the jump.
    assert!(v.app.frame());
    assert_eq!(v.heard(), [], "a jump at rest tells nothing");
    v.app.assert_at_rest();
}

/// A finger on an animated scroll stops it and holds the content, as on a fling: `Dragging` at
/// the down, `Idle` at the lift, and no tap.
#[test]
fn a_touch_stops_an_animated_scroll() {
    let mut v = Handled::rows(30);
    v.call(|h| h.animate_to(2_000.0));
    v.app.frames(3);
    touch(&mut v.app, PointerPhase::Down, 500.0);
    assert_eq!(v.heard(), [Animating, Dragging]);
    let held = v.offset();
    assert!(held > 0.0 && held < 2_000.0, "stopped on the way: {held}");
    v.app.frames(5);
    assert_eq!(v.offset(), held, "held under the finger");
    touch(&mut v.app, PointerPhase::Up, 500.0);
    assert_eq!(v.heard(), [Animating, Dragging, Idle]);
    v.app.assert_at_rest();
    assert_eq!(v.offset(), held);
    assert!(v.log.borrow().is_empty(), "no tap: {:?}", v.log.borrow());
}

#[test]
fn jump_to_row_puts_row_at_top() {
    let mut v = Handled::list(|| 1_000, 100.0);
    v.call(|h| h.jump_to_row(42));
    assert_eq!(v.offset(), 4_200.0);
    v.app.settle();
    assert_eq!(v.heard(), [], "a jump at rest tells nothing");
    v.app.assert_at_rest();
    v.call(|h| h.animate_to_row(10));
    v.app.settle();
    assert_eq!(v.offset(), 1_000.0);
    assert_eq!(v.heard(), [Animating, Idle]);
}

/// Rows taller than the viewport, so the last row's top lies inside the range: an index past
/// the end is the last row. An empty list takes no row call.
#[test]
fn row_index_past_end_clamps_to_last() {
    let mut v = Handled::list(|| 10, 1_000.0);
    v.call(|h| h.jump_to_row(50));
    assert_eq!(v.offset(), 9_000.0, "row 9's top");
    v.call(|h| h.jump_to_row(0));
    v.call(|h| h.animate_to_row(usize::MAX));
    v.app.settle();
    assert_eq!(v.offset(), 9_000.0);
    let mut empty = Handled::list(|| 0, 100.0);
    empty.call(|h| h.jump_to_row(3));
    empty.call(|h| h.animate_to_row(3));
    assert_eq!(empty.offset(), 0.0);
    assert_eq!(empty.heard(), []);
    empty.app.assert_at_rest();
}

/// A plain scroll view has no rows: the row calls change nothing, not even a fling.
#[test]
fn row_calls_on_scroll_view_do_nothing() {
    let mut v = Handled::rows(40);
    flick(&mut v.app, 600.0, 20.0);
    v.app.frames(2);
    v.call(|h| h.jump_to_row(3));
    v.call(|h| h.animate_to_row(3));
    assert_eq!(v.heard(), [Dragging, Flinging], "the fling goes on");
    v.app.settle();
    assert_eq!(v.heard(), [Dragging, Flinging, Idle]);
    assert!(v.offset() > 300.0, "the fling's end, not row 3");
}

/// A handle whose view was dropped does nothing; a handle a later view bound moves only that
/// view, even when the earlier view goes after the later one bound it.
#[test]
fn handle_of_a_dropped_view_does_nothing() {
    let slot: Slot<(ScrollHandle, Signal<u8>, [Signal<f32>; 2])> = Rc::default();
    let keep = slot.clone();
    let log = Log::default();
    let mut app = TestApp::new(move || {
        let (handle, which) = (ScrollHandle::new(), signal(0_u8));
        let offsets = [signal(0.0_f32), signal(0.0_f32)];
        keep.set(Some((handle, which, offsets)));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_children(root, move |cx| -> Vec<ElementId> {
                let Some(&offset) = offsets.get(usize::from(which.get())) else {
                    return Vec::new();
                };
                let rows: Vec<_> = (0..40).map(|i| list_row(i, &log, false)).collect();
                vec![scroll_view(rows).offset(offset).handle(handle).build(cx)]
            });
            root
        }
    });
    let (handle, which, [first, second]) = slot.get().expect("built");
    app.update(|| which.set(1));
    app.update(|| handle.jump_to(300.0));
    assert_eq!(
        app.update(|| second.get_untracked()),
        300.0,
        "the view shown"
    );
    assert_eq!(
        app.update(|| first.get_untracked()),
        0.0,
        "the view dropped"
    );
    app.update(|| which.set(2));
    app.update(|| {
        handle.jump_to(500.0);
        handle.animate_to(700.0);
        handle.jump_to_row(2);
    });
    assert_eq!(app.update(|| second.get_untracked()), 300.0, "dropped too");
    app.settle();
    app.assert_at_rest();
}

/// A handle made in a scope that is gone does nothing: its calls neither panic nor move the
/// view it was bound to, which was built outside that scope and lives on.
#[test]
fn handle_of_a_gone_scope_does_nothing() {
    type Gone = (Slot<ScrollHandle>, Signal<bool>, Signal<f32>);
    let slot: Slot<Gone> = Rc::default();
    let keep = slot.clone();
    let (log, heard) = (Log::default(), Heard::default());
    let h = heard.clone();
    let mut app = TestApp::new(move || {
        let (handle_slot, made, offset) = (Slot::default(), signal(true), signal(0.0_f32));
        keep.set(Some((Rc::clone(&handle_slot), made, offset)));
        let handle_slot_for_view = Rc::clone(&handle_slot);
        // The handle lives in this scope, which `made` drops; the view does not.
        let maker = move |cx: &mut BuildCx| {
            let holder = cx.element();
            let handle_slot = Rc::clone(&handle_slot);
            cx.bind_children(holder, move |_| -> Vec<ElementId> {
                if made.get() {
                    handle_slot.set(Some(ScrollHandle::new()));
                }
                Vec::new()
            });
            holder
        };
        // Built after the maker, outside its scope, bound to the handle it made.
        let view = move |cx: &mut BuildCx| {
            let handle = handle_slot_for_view.get().expect("the maker ran first");
            let rows: Vec<_> = (0..40).map(|i| list_row(i, &log, false)).collect();
            scroll_view(rows)
                .offset(offset)
                .handle(handle)
                .on_phase(move |p| h.borrow_mut().push(p))
                .build(cx)
        };
        crate::column((maker, view))
    });
    let (handle_slot, made, offset) = slot.take().expect("built");
    let handle = handle_slot.get().expect("made");
    app.update(|| made.set(false));
    app.settle();
    app.update(|| {
        handle.jump_to(500.0);
        handle.animate_to(700.0);
        handle.jump_to_row(3);
        handle.animate_to_row(3);
    });
    assert_eq!(app.update(|| offset.get_untracked()), 0.0, "nothing moved");
    assert_eq!(*heard.borrow(), [], "nothing heard");
    app.assert_at_rest();
}

/// A handle whose own scope is gone, bound to a view: binding it does nothing, and nor do its
/// calls. The view scrolls on as one without a handle.
#[test]
fn a_gone_handle_bound_to_a_view_does_nothing() {
    let slot: Slot<(Signal<bool>, Signal<f32>, Slot<ScrollHandle>)> = Rc::default();
    let keep = slot.clone();
    let log = Log::default();
    let mut app = TestApp::new(move || {
        let (made, offset, handle_slot) = (signal(true), signal(0.0_f32), Slot::default());
        keep.set(Some((made, offset, Rc::clone(&handle_slot))));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let handle_slot = Rc::clone(&handle_slot);
            let log = log.clone();
            cx.bind_children(root, move |cx| -> Vec<ElementId> {
                // Rebuilt when `made` flips: the handle of the first build is gone then, and
                // the second build binds that dead handle to a new view.
                let handle = if made.get() {
                    let h = ScrollHandle::new();
                    handle_slot.set(Some(h));
                    h
                } else {
                    handle_slot.get().expect("made by the first build")
                };
                let rows: Vec<_> = (0..40).map(|i| list_row(i, &log, false)).collect();
                vec![scroll_view(rows).offset(offset).handle(handle).build(cx)]
            });
            root
        }
    });
    let (made, offset, handle_slot) = slot.take().expect("built");
    app.update(|| made.set(false));
    app.settle();
    let handle = handle_slot.get().expect("made");
    app.update(|| {
        handle.jump_to(500.0);
        handle.animate_to(700.0);
        handle.jump_to_row(3);
    });
    assert_eq!(app.update(|| offset.get_untracked()), 0.0, "nothing moved");
    app.assert_at_rest();
    flick(&mut app, 600.0, 20.0);
    app.settle();
    assert!(
        app.update(|| offset.get_untracked()) > 0.0,
        "it still scrolls"
    );
}

/// `animate_to` with a target that is not finite leaves a fling exactly as it is: its offsets
/// frame by frame and its phases match a fling with no call.
#[test]
fn a_non_finite_target_leaves_a_fling_alone() {
    let mut runs = Vec::new();
    for call in [false, true] {
        let mut v = Handled::rows(40);
        flick(&mut v.app, 600.0, 20.0);
        v.app.frames(2);
        if call {
            v.call(|h| {
                h.animate_to(f32::NAN);
                h.animate_to(f32::INFINITY);
            });
        }
        let offsets = v.run();
        runs.push((offsets, v.heard()));
    }
    assert_eq!(runs[0], runs[1]);
    assert_eq!(runs[1].1, [Dragging, Flinging, Idle]);
}

/// Two views bound to one handle: the handle moves the one bound last, and keeps it when the
/// view bound first goes.
#[test]
fn a_handle_bound_twice_keeps_the_last() {
    type Bound = (ScrollHandle, Signal<bool>, Signal<f32>, Signal<f32>);
    let slot: Slot<Bound> = Rc::default();
    let keep = slot.clone();
    let log = Log::default();
    let mut app = TestApp::new(move || {
        let (handle, shown) = (ScrollHandle::new(), signal(true));
        let (first, second) = (signal(0.0_f32), signal(0.0_f32));
        keep.set(Some((handle, shown, first, second)));
        let view = move |offset: Signal<f32>, log: &Log| {
            let rows: Vec<_> = (0..20).map(|i| list_row(i, log, false)).collect();
            scroll_view(rows)
                .extent(400.0)
                .offset(offset)
                .handle(handle)
        };
        let early = log.clone();
        // The first view, built first, in a scope of its own that `shown` drops.
        let maybe_first = move |cx: &mut BuildCx| {
            let holder = cx.element();
            let log = early.clone();
            cx.bind_children(holder, move |cx| -> Vec<ElementId> {
                if shown.get() {
                    vec![view(first, &log).build(cx)]
                } else {
                    Vec::new()
                }
            });
            holder
        };
        crate::column((maybe_first, view(second, &log)))
    });
    let (handle, shown, first, second) = slot.get().expect("built");
    app.update(|| handle.jump_to(300.0));
    let offsets = move || (first.get_untracked(), second.get_untracked());
    assert_eq!(app.update(offsets), (0.0, 300.0), "the view bound last");
    app.update(|| shown.set(false));
    app.update(|| handle.jump_to(600.0));
    assert_eq!(app.update(offsets), (0.0, 600.0), "still bound");
}

/// A mid-animation frame that builds no row costs what a mid-fling frame of the same view
/// costs, and both are pinned.
#[test]
fn animated_scroll_frames_cost_their_pinned_count() {
    let mut flung = Handled::rows(40);
    flick(&mut flung.app, 600.0, 20.0);
    flung.app.frames(4);
    let app = &mut flung.app;
    let (drawn, fling_ops) = heap::count(|| app.frame());
    assert!(drawn, "mid-fling");
    let mut animated = Handled::rows(40);
    animated.call(|h| h.animate_to(2_000.0));
    animated.app.frames(4);
    let app = &mut animated.app;
    let (drawn, ops) = heap::count(|| app.frame());
    assert!(drawn, "mid-animation");
    assert_eq!(animated.heard(), [Animating], "still animating");
    assert_eq!((ops, fling_ops), (ANIMATED_FRAME_OPS, ANIMATED_FRAME_OPS));
}

#[test]
fn animated_scroll_ends_at_rest() {
    let mut v = Handled::list(|| 1_000, 100.0);
    v.call(|h| h.animate_to_row(20));
    v.app.settle();
    assert_eq!(v.offset(), 2_000.0);
    v.app.assert_at_rest();
    v.app.assert_steady();
}

/// A listener that animates on `Idle` and jumps on `Animating` changes the phase each time it
/// hears one: the tell stops at its bound and warns once. The animation it left running goes
/// on at the next frame, which tells the bound again and warns no more.
#[test]
fn an_animate_and_jump_listener_is_bounded() {
    let mut v = Handled::new(FlingCurve::Spline, |p| {
        let (handle, heard) = (p.handle, p.heard.clone());
        let rows: Vec<_> = (0..40).map(|i| list_row(i, &p.log, false)).collect();
        scroll_view(rows).handle(handle).on_phase(move |phase| {
            heard.borrow_mut().push(phase);
            match phase {
                Idle => handle.animate_to(2_000.0),
                Animating => handle.jump_to(0.0),
                _ => {}
            }
        })
    });
    v.call(|h| h.animate_to(2_000.0));
    let heard = v.heard();
    assert_eq!(heard.len(), 8, "{heard:?}");
    assert_eq!(heard[..2], [Animating, Idle]);
    let warnings = v.app.app_mut().take_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(
        (warnings[0].kind, warnings[0].count),
        ("ScrollPhaseLoop", 8)
    );
    assert!(v.app.frame(), "the animation it left runs");
    assert_eq!(
        v.heard().len(),
        16,
        "the frame tells the bound: {:?}",
        v.heard()
    );
    assert!(v.app.app_mut().take_warnings().is_empty(), "warned once");
}

/// A listener that starts an animated scroll when a fling ends gets it run to its end: the
/// frame that ended the fling keeps the frames coming.
#[test]
fn an_idle_listener_can_start_an_animation() {
    let mut v = Handled::new(FlingCurve::Spline, |p| {
        let (handle, heard) = (p.handle, p.heard.clone());
        let rows: Vec<_> = (0..40).map(|i| list_row(i, &p.log, false)).collect();
        let once = Cell::new(true);
        scroll_view(rows)
            .offset(p.offset)
            .handle(handle)
            .on_phase(move |phase| {
                heard.borrow_mut().push(phase);
                if phase == Idle && once.replace(false) {
                    handle.animate_to(0.0);
                }
            })
    });
    flick(&mut v.app, 600.0, 20.0);
    v.app.settle();
    assert_eq!(v.heard(), [Dragging, Flinging, Idle, Animating, Idle]);
    assert_eq!(v.offset(), 0.0, "animated back to the start");
    v.app.assert_at_rest();
}

/// A listener that jumps when a frame tells it `Bouncing` stops the motion inside that frame,
/// which then paints the jump and asks for no frame more.
#[test]
fn a_jump_in_a_frames_tell_ends_the_frames() {
    let mut v = Handled::new(FlingCurve::Spline, |p| {
        let (handle, heard) = (p.handle, p.heard.clone());
        let rows: Vec<_> = (0..12).map(|i| list_row(i, &p.log, false)).collect();
        scroll_view(rows)
            .offset(p.offset)
            .handle(handle)
            .on_phase(move |phase| {
                heard.borrow_mut().push(phase);
                if phase == ScrollPhase::Bouncing {
                    handle.jump_to(100.0);
                }
            })
    });
    flick(&mut v.app, 600.0, 40.0);
    while !v.heard().contains(&ScrollPhase::Bouncing) {
        assert!(v.app.frame(), "it reaches the end");
    }
    assert_eq!(v.heard(), [Dragging, Flinging, ScrollPhase::Bouncing, Idle]);
    assert_eq!(v.offset(), 100.0);
    v.app.assert_at_rest();
}

/// A wheel step, an accessibility page, a write of the offset and a jump each stop an animated
/// scroll where they put it, and tell `Idle`.
#[test]
fn wheel_page_or_jump_stops_an_animation() {
    use framebind_test::accesskit::{Action, ActionRequest, Role, TreeId};
    type Stop = fn(&mut Handled);
    let page: Stop = |v| {
        let tree = v.app.app_mut().accessibility_tree();
        let (id, _) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::ScrollView)
            .expect("a scroll view");
        let paged = v.app.app_mut().accessibility_action(ActionRequest {
            action: Action::ScrollDown,
            target_tree: TreeId::ROOT,
            target_node: *id,
            data: None,
        });
        assert!(paged, "it pages");
    };
    let stops: [(&str, Stop); 4] = [
        ("wheel", |v| v.app.wheel((ACROSS_DP, 400.0), (0.0, -40.0))),
        ("page", page),
        ("write", |v| {
            let offset = v.offset;
            v.app.update(|| offset.set(500.0));
        }),
        ("jump", |v| v.call(|h| h.jump_to(500.0))),
    ];
    for (name, stop) in stops {
        let mut v = Handled::rows(40);
        v.call(|h| h.animate_to(2_000.0));
        v.app.frames(3);
        stop(&mut v);
        assert_eq!(v.heard(), [Animating, Idle], "{name}");
        let stopped = v.offset();
        v.app.settle();
        assert_eq!(v.offset(), stopped, "{name}: it stays");
        assert_ne!(stopped, 2_000.0, "{name}: stopped on the way");
        v.app.assert_at_rest();
    }
}

/// A focused field's caret, animated out of view, is revealed when the field asks: the reveal
/// stops the animated scroll and tells `Idle`.
#[test]
fn a_reveal_stops_an_animation() {
    let mut v = Handled::new(FlingCurve::Spline, |p| {
        let buffer = signal(framebind_core::EditBuffer::new("hello"));
        scroll_view((gap(100.0), crate::text_field(buffer), gap(3_000.0)))
            .offset(p.offset)
            .handle(p.handle)
            .on_phase(p.listener())
    });
    v.app.tap_at(ACROSS_DP, 120.0);
    v.app.settle();
    v.call(|h| h.animate_to(2_000.0));
    v.app.frames(4);
    assert!(v.offset() > 200.0, "the field is out of view");
    assert!(v.app.app_mut().ime_edit(framebind_core::ImeEdit::Commit {
        text: "!".to_owned(),
        cursor: 1,
    }));
    v.app.frames(2);
    assert_eq!(v.heard(), [Animating, Idle]);
    assert!(v.offset() < 100.0, "revealed");
}

/// Under `FlingCurve::Host` an animated scroll that replaces a host glide stops the host's
/// fling.
#[test]
fn animate_to_stops_a_host_glide() {
    let mut v = Handled::new(FlingCurve::Host, |p| {
        let rows: Vec<_> = (0..40).map(|i| list_row(i, &p.log, false)).collect();
        scroll_view(rows)
            .offset(p.offset)
            .handle(p.handle)
            .on_phase(p.listener())
    });
    flick(&mut v.app, 600.0, 20.0);
    let id = the_host_fling(v.app.app_mut());
    v.call(|h| h.animate_to(0.0));
    let stops: Vec<_> = v
        .app
        .app_mut()
        .take_requests()
        .into_iter()
        .filter(|r| matches!(r, PlatformRequest::FlingStop { id: stopped } if *stopped == id))
        .collect();
    assert_eq!(stops.len(), 1, "{stops:?}");
    assert_eq!(v.heard(), [Dragging, Flinging, Animating]);
    v.app.settle();
    assert_eq!(v.offset(), 0.0);
}

/// Rows removed under an animated scroll move its target into the new range: it lands on the
/// new end.
#[test]
fn content_shrinking_mid_animation_retargets_it() {
    let len = Rc::new(Cell::new(None::<Signal<usize>>));
    let keep = Rc::clone(&len);
    let mut v = Handled::new(FlingCurve::Spline, move |p| {
        let n = signal(100_usize);
        keep.set(Some(n));
        virtual_list(move || n.get(), 100.0, |_| |cx: &mut BuildCx| cx.element())
            .offset(p.offset)
            .handle(p.handle)
            .on_phase(p.listener())
    });
    let rows = len.get().expect("built");
    v.call(|h| h.animate_to(2_000.0));
    v.app.frames(2);
    v.app.update(|| rows.set(25));
    v.app.settle();
    let landed = v.offset();
    assert_eq!(v.heard(), [Animating, Idle]);
    v.call(|h| h.jump_to(1e9));
    assert_eq!(v.offset(), landed, "it landed on the new end");
    assert!(landed < 2_000.0);
}

/// Rows removed while an animated scroll is fast and near the new end: the content never shows
/// past that end on the way to it (a spring retargeted at its speed would overshoot it).
#[test]
fn retargeted_animation_never_passes_the_end() {
    for frames in 3..=5 {
        let len = Rc::new(Cell::new(None::<Signal<usize>>));
        let keep = Rc::clone(&len);
        let mut v = Handled::new(FlingCurve::Spline, move |p| {
            let n = signal(100_usize);
            keep.set(Some(n));
            virtual_list(move || n.get(), 100.0, |_| |cx: &mut BuildCx| cx.element())
                .offset(p.offset)
                .handle(p.handle)
        });
        let rows = len.get().expect("built");
        v.call(|h| h.animate_to(2_000.0));
        v.app.frames(frames);
        v.app.update(|| rows.set(25));
        let offsets = v.run();
        let end = *offsets.last().expect("a frame");
        v.call(|h| h.jump_to(1e9));
        assert_eq!(
            v.offset(),
            end,
            "after {frames} frames: it lands on the end"
        );
        assert!(
            offsets.iter().all(|&o| (0.0..=end).contains(&o)),
            "after {frames} frames: {offsets:?}"
        );
    }
}

/// A call that has nowhere to go moves nothing and asks for no frame: an animated scroll to
/// where the content is, and a target that is not finite.
#[test]
fn animate_to_where_it_is_wants_no_frame() {
    let mut v = Handled::rows(30);
    v.call(|h| h.jump_to(500.0));
    v.app.settle();
    v.call(|h| h.animate_to(500.0));
    v.call(|h| {
        h.animate_to(f32::NAN);
        h.jump_to(f32::INFINITY);
    });
    assert_eq!(v.offset(), 500.0);
    assert_eq!(v.heard(), []);
    v.app.assert_at_rest();
}

/// An animated scroll asked for during a drag ends the drag, as a jump does: the finger's
/// next moves move nothing, and the content lands on the target.
#[test]
fn animate_to_during_a_drag_ends_it() {
    let mut v = Handled::rows(30);
    touch(&mut v.app, PointerPhase::Down, 600.0);
    touch(&mut v.app, PointerPhase::Move, 560.0);
    assert_eq!(v.heard(), [Dragging]);
    v.call(|h| h.animate_to(1_500.0));
    assert_eq!(v.heard(), [Dragging, Animating]);
    touch(&mut v.app, PointerPhase::Move, 400.0);
    touch(&mut v.app, PointerPhase::Up, 400.0);
    v.app.settle();
    assert_eq!(v.offset(), 1_500.0);
    assert_eq!(v.heard(), [Dragging, Animating, Idle]);
}

/// `jump_to` jumps as a write of the offset does: during a fling it stops the fling there.
#[test]
fn jump_to_stops_a_fling() {
    let mut v = Handled::rows(40);
    flick(&mut v.app, 600.0, 20.0);
    v.app.frames(2);
    v.call(|h| h.jump_to(500.0));
    assert_eq!(v.offset(), 500.0);
    assert_eq!(v.heard(), [Dragging, Flinging, Idle]);
    v.app.settle();
    v.app.assert_at_rest();
    assert_eq!(v.offset(), 500.0);
}

/// A view at rest asks for nothing whether or not a handle is bound.
#[test]
fn a_bound_view_at_rest_asks_for_nothing() {
    let mut v = Handled::new(FlingCurve::Spline, |p| {
        crate::column((gap(10.0), scroll_view((gap(5_000.0),)).handle(p.handle)))
    });
    v.app.assert_at_rest();
    v.app.assert_steady();
    v.call(|h| h.animate_to(800.0));
    v.app.settle();
    v.app.assert_at_rest();
}

/// A view bound later goes, as a pinned copy of a list's header does: the handle moves the view
/// bound before it again.
#[test]
fn a_handle_goes_back_to_the_view_before() {
    let made: Slot<(ScrollHandle, Signal<f32>, Signal<bool>)> = Rc::default();
    let keep = made.clone();
    let mut app = TestApp::new(move || {
        let (handle, offset, second) = (ScrollHandle::new(), signal(0.0), signal(true));
        keep.set(Some((handle, offset, second)));
        move |cx: &mut BuildCx| -> ElementId {
            let rows = || virtual_list(|| 100, 50.0, |_| crate::text("Row")).extent(300.0);
            let own = rows().offset(offset).handle(handle).build(cx);
            let holder = cx.element();
            cx.bind_children(holder, move |cx| {
                let copy = second.get().then(|| rows().handle(handle).build(cx));
                copy.into_iter().collect()
            });
            let root = cx.element();
            cx.set_children(root, &[own, holder]);
            root
        }
    });
    let (handle, offset, second) = made.take().expect("built");
    app.update(|| handle.jump_to(100.0));
    app.settle();
    assert_eq!(
        app.update(|| offset.get_untracked()),
        0.0,
        "the later one moved"
    );
    app.update(|| second.set(false));
    app.settle();
    app.update(|| handle.jump_to(100.0));
    app.settle();
    assert_eq!(app.update(|| offset.get_untracked()), 100.0);
}
