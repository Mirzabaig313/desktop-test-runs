//! The navigator: a stack of screens with animated pushes and pops, and Android-style
//! predictive back.
//!
//! Each screen is a keyed child of the navigator ([`BuildCx::bind_keyed_children`], keyed by a
//! screen id that only grows), so it lives in its own scope and keeps its state while screens
//! above it come and go. Motion is a paint translation of the screen
//! ([`BuildCx::bind_transform`]): a transition repaints but never lays out. The springs run
//! in a [`ticker`], with time only from the frames.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use framebind_core::{
    BackEdge, BackEvent, BuildCx, Dimension, ElementId, LayoutStyle, Rgba, Semantics, Signal,
    SpringConfig, Ticker, Timer, Transform, View, Visual, after, effect, on_cleanup, signal,
    ticker, untrack,
};

use crate::containers::fill_parent;
use crate::look::theme_source;
use crate::scroll::finite;
use crate::settle::{spring_toward, valid_scale};

/// Pushes, pops and the return of a cancelled predictive back.
const SPRING: SpringConfig = SpringConfig::SNAPPY;
/// How far the screen below a fully pushed one is shifted towards the start, as a share of
/// the width.
const UNDER_SHIFT: f32 = 0.25;
/// The dim of the screen below a fully pushed one: the alpha of black that
/// [`Visual::darken`] takes. The page darkens its colours; no black layer is drawn over it.
const DIM: f32 = 0.3;
/// How far a predictive back at full progress moves the top screen, as a share of the width.
const BACK_SHIFT: f32 = 0.08;
/// A screen sliding out is gone this close to the end edge (dp).
const OUT_DP: f32 = 0.5;
/// The root screen's id.
const ROOT: u64 = 0;
/// A pushed screen ignores input for this long (ms of frames): the second tap of a double tap
/// on whatever pushed it would otherwise land on the new screen sliding in under the finger.
const ENTER_BLOCK_MS: f32 = 150.0;
/// A predictive back with no event for this long (ms) is dropped: the host never ended it.
const GESTURE_TIMEOUT_MS: u32 = 5_000;
/// How long a push or pop takes, and the settle of a predictive back, while reduce motion is on
/// (ms of frames): the screen fades in or out where it is, with no slide and no dim.
const REDUCED_MS: f32 = 150.0;

type Factory = Box<dyn FnOnce() -> Box<dyn View>>;
/// What builds the root screen: see [`navigator`].
type RootBuilder = Box<dyn FnOnce(Navigator) -> Box<dyn View>>;

/// How one screen is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    /// The screen's x, in dp.
    x: f32,
    /// How much its page is darkened, 0..=[`DIM`]: the alpha of black that
    /// [`Visual::darken`] takes (`DIM × cover`).
    dim: f32,
    /// Its input is blocked: it is not the top screen, or it was pushed less than
    /// [`ENTER_BLOCK_MS`] ago.
    blocking: bool,
    /// Hidden from accessibility services: it is not the top screen (it is covered, or sliding
    /// out). A screen just pushed is shown to them at once: the entry block guards touches.
    hidden: bool,
}

/// The signals one built screen's page follows: its [`Look`], and its opacity, 0..=1 (below 1
/// only while a reduced push or pop fades it). The opacity is a signal of its own so the page
/// of a screen that never fades does not run its binding again when only the look moves.
#[derive(Clone, Copy, Debug)]
struct ScreenSignals {
    look: Signal<Look>,
    opacity: Signal<f32>,
}

/// One screen's motion. Positions are shares of the navigator's width.
#[derive(Clone, Copy, Debug)]
struct Screen {
    id: u64,
    /// How far in it is: 1 in place, 0 just past the end edge.
    e: f32,
    /// Its velocity, in shares of the width per second.
    ev: f32,
    /// The predictive-back shift, signed (positive is towards the end edge).
    s: f32,
    sv: f32,
    /// Popped: it slides out, then goes.
    exiting: bool,
    /// How long it has been on the stack (ms of frames), counted up to [`ENTER_BLOCK_MS`].
    age_ms: f32,
    /// Its motion is the reduced one: `e` is how far it has faded in, it takes no part of its
    /// place from `e`, and it neither shifts nor dims the screen below. Fixed when the screen
    /// starts to move from rest ([`Screen::begin`]), so a transition ends as it began.
    reduced: bool,
}

impl Screen {
    fn new(id: u64, e: f32) -> Screen {
        Screen {
            id,
            e,
            ev: 0.0,
            s: 0.0,
            sv: 0.0,
            exiting: false,
            age_ms: 0.0,
            reduced: false,
        }
    }

    /// Takes the motion the setting asks for when the screen starts to move from rest. A screen
    /// that is already moving keeps its own: it turns round, or finishes, as it began.
    fn begin(&mut self, reduced: bool) {
        if self.at_rest() {
            self.reduced = reduced;
        }
    }

    /// The screen's place as a share of the width from the start edge: 0 in place, 1 just past
    /// the end edge. A reduced screen does not slide, so only the predictive-back shift moves it.
    fn place(&self) -> f32 {
        if self.reduced {
            self.s
        } else {
            1.0 - self.e + self.s
        }
    }

    /// The opacity of its page, 0..=1.
    fn opacity(&self) -> f32 {
        if self.reduced && self.e.is_finite() {
            self.e.clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    /// Moves `e` towards `target` (1 in, 0 out) by `dt` ms: a spring, or a linear fade of
    /// [`REDUCED_MS`] when reduced. Returns whether it still moves.
    fn move_in_or_out(&mut self, target: f32, dt: f32, px: f32) -> bool {
        if self.reduced {
            self.ev = 0.0;
            ramp_to(&mut self.e, target, dt / REDUCED_MS)
        } else {
            spring_to(&mut self.e, &mut self.ev, target, dt, px)
        }
    }

    /// Settles the predictive-back shift towards 0 by `dt` ms: a spring, or a linear return of
    /// at most [`REDUCED_MS`] when reduced. A reduced screen on its way out stays where the
    /// finger left it while it fades. Returns whether it still moves.
    fn settle_shift(&mut self, dt: f32, px: f32) -> bool {
        if !self.reduced {
            return spring_to(&mut self.s, &mut self.sv, 0.0, dt, px);
        }
        self.sv = 0.0;
        !self.exiting && ramp_to(&mut self.s, 0.0, dt * BACK_SHIFT / REDUCED_MS)
    }

    /// A popped screen is gone: it is at the end edge, or, reduced, faded out.
    fn is_gone(&self, width: f32) -> bool {
        if self.reduced {
            self.e <= 0.0
        } else {
            (self.e - self.s) * width <= OUT_DP
        }
    }

    /// Pushed less than [`ENTER_BLOCK_MS`] ago: it takes no input yet.
    fn entering(&self) -> bool {
        self.age_ms < ENTER_BLOCK_MS
    }

    fn at_rest(&self) -> bool {
        !self.exiting && self.e == 1.0 && self.ev == 0.0 && self.s == 0.0 && self.sv == 0.0
    }

    /// How much of the screen below it covers (0..=1): it follows the screen's visible place,
    /// so the one below moves with a predictive back too, and nothing jumps when it pops.
    fn cover(&self) -> f32 {
        if self.reduced {
            return 0.0;
        }
        let c = self.e - self.s;
        if c.is_finite() {
            c.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// The stack's motion, with no signals: the navigator feeds it calls, events and frames.
#[derive(Debug)]
struct Stack {
    /// Bottom first. Screens sliding out are always above the others.
    screens: Vec<Screen>,
    /// A predictive back is following the finger on the top screen, started at this edge.
    gesture: Option<BackEdge>,
    /// A push or pop ended the gesture in progress: the rest of it (its `Progress`, then its
    /// `Cancelled` or `Invoked`) was meant for the screen that was on top, so it is swallowed
    /// until the next `Started`.
    interrupted: bool,
    /// The edge of the last `Started`, until that gesture ends: a `Progress` with no gesture
    /// held (its `Started` lost, or the gesture dropped by the timeout) goes on from it.
    last_edge: Option<BackEdge>,
    /// The navigator's width in dp (0 until it is laid out).
    width: f32,
    /// Physical pixels per dp (the display density).
    scale: f32,
    /// Whether reduce motion is on: set before each call that can start a transition, and read
    /// where it starts.
    reduced: bool,
}

impl Stack {
    fn new(root: u64) -> Stack {
        Stack {
            screens: vec![Screen {
                // The root is there from the start: nothing pushed it under a finger.
                age_ms: ENTER_BLOCK_MS,
                ..Screen::new(root, 1.0)
            }],
            gesture: None,
            interrupted: false,
            last_edge: None,
            width: 0.0,
            scale: 1.0,
            reduced: false,
        }
    }

    fn ids(&self) -> Vec<u64> {
        self.screens.iter().map(|s| s.id).collect()
    }

    /// The top screen that is not sliding out.
    fn top(&self) -> Option<usize> {
        self.screens.iter().rposition(|s| !s.exiting)
    }

    /// The screens that are not sliding out.
    fn depth(&self) -> usize {
        self.screens.iter().filter(|s| !s.exiting).count()
    }

    fn set_width(&mut self, w: f32) {
        self.width = finite(w).max(0.0);
    }

    fn set_scale(&mut self, scale: f32) {
        self.scale = valid_scale(scale);
    }

    fn set_reduced(&mut self, reduced: bool) {
        self.reduced = reduced;
    }

    /// Ends a predictive back in progress because the stack changed under it: the rest of
    /// its events are swallowed (see `interrupted`).
    /// Returns whether a gesture was in progress (its timeout is to be cancelled).
    fn interrupt(&mut self) -> bool {
        let took = self.gesture.take().is_some();
        if took {
            self.interrupted = true;
        }
        took
    }

    /// The gesture is over for sure (the user touched the app, or it went to the background):
    /// drops a predictive back the host never ended (the top screen springs back), and what is
    /// left of an interrupted one. Returns whether there was either.
    fn drop_gesture(&mut self) -> bool {
        let held = self.gesture.take().is_some() || self.interrupted;
        self.interrupted = false;
        self.last_edge = None;
        held
    }

    /// A held predictive back went quiet for [`GESTURE_TIMEOUT_MS`]: the top screen springs
    /// back. An interrupted gesture stays interrupted, and the edge is kept: a finger may only
    /// be resting, and what it does next still belongs to that gesture. Returns whether one
    /// was held.
    fn drop_held(&mut self) -> bool {
        self.gesture.take().is_some()
    }

    /// Pushes screen `id` just past the end edge. The screens still sliding out go at once
    /// (their ids are returned), and a predictive back in progress is interrupted (true
    /// with them when there was one).
    fn push(&mut self, id: u64) -> (Vec<u64>, bool) {
        let mut removed = Vec::new();
        self.screens.retain(|s| {
            if s.exiting {
                removed.push(s.id);
            }
            !s.exiting
        });
        let interrupted = self.interrupt();
        self.screens.push(Screen {
            reduced: self.reduced,
            ..Screen::new(id, 0.0)
        });
        (removed, interrupted)
    }

    /// [`Stack::pop_top`] for the app: a predictive back in progress is interrupted. Returns
    /// whether it popped, and whether it interrupted a gesture.
    fn pop(&mut self) -> (bool, bool) {
        let popped = self.pop_top();
        (popped, popped && self.interrupt())
    }

    /// Starts sliding the top screen out from wherever it is: a screen still sliding in
    /// turns round where it is. False on the root screen.
    fn pop_top(&mut self) -> bool {
        if self.depth() <= 1 {
            return false;
        }
        let Some(top) = self.top() else { return false };
        let s = &mut self.screens[top];
        s.begin(self.reduced);
        s.exiting = true;
        // Only velocity already heading out is kept: momentum of a push would carry the screen
        // further in before it turned, which reads as a jump the wrong way.
        s.ev = s.ev.min(0.0);
        true
    }

    /// Handles a back event; false when it is the platform's (the root screen).
    fn back(&mut self, e: BackEvent) -> bool {
        if self.interrupted {
            match e {
                BackEvent::Started { .. } => self.interrupted = false,
                // Handled (true): the platform must not act on a gesture the app took, which
                // on the root screen would leave the app.
                BackEvent::Progress { .. } => return true,
                BackEvent::Cancelled | BackEvent::Invoked => {
                    self.interrupted = false;
                    self.last_edge = None;
                    return true;
                }
                _ => return false,
            }
        }
        match e {
            BackEvent::Started { edge } => {
                if self.depth() <= 1 {
                    return false;
                }
                // A push in progress carries on under the finger (`step` keeps springing it in).
                if let Some(top) = self.top() {
                    self.screens[top].begin(self.reduced);
                }
                self.gesture = Some(edge);
                self.last_edge = Some(edge);
                true
            }
            BackEvent::Progress { fraction } => {
                if self.depth() <= 1 {
                    return false;
                }
                // A progress with no gesture held goes on from the last start's edge (one the
                // timeout dropped), or from the left edge (a lost `Started`).
                if self.gesture.is_none()
                    && let Some(top) = self.top()
                {
                    self.screens[top].begin(self.reduced);
                }
                let edge = *self
                    .gesture
                    .get_or_insert(self.last_edge.unwrap_or(BackEdge::Left));
                if fraction.is_finite()
                    && let Some(top) = self.top()
                {
                    // Towards the end edge from the left, the start from the right; a gesture
                    // with no edge does not shift (the screen below still shows, dimmed).
                    let sign = match edge {
                        BackEdge::Left => 1.0,
                        BackEdge::Right => -1.0,
                        _ => 0.0,
                    };
                    let s = &mut self.screens[top];
                    s.s = sign * BACK_SHIFT * fraction.clamp(0.0, 1.0);
                    s.sv = 0.0;
                }
                true
            }
            BackEvent::Cancelled => {
                self.last_edge = None;
                self.gesture.take().is_some()
            }
            BackEvent::Invoked => {
                self.gesture = None;
                self.last_edge = None;
                self.pop_top()
            }
            _ => false,
        }
    }

    /// Moves every screen on by `dt_ms`. Returns whether anything still moves, and the ids of
    /// the screens that finished sliding out (gone now).
    fn step(&mut self, dt_ms: f32) -> (bool, Vec<u64>) {
        let dt = finite(dt_ms).max(0.0);
        let w = self.width.max(1.0);
        let px = w * self.scale;
        let top = self.top();
        let gesture = self.gesture.is_some();
        let mut moving = false;
        for (i, s) in self.screens.iter_mut().enumerate() {
            let target = if s.exiting { 0.0 } else { 1.0 };
            moving |= s.move_in_or_out(target, dt, px);
            if s.entering() {
                s.age_ms = (s.age_ms + dt).min(ENTER_BLOCK_MS);
                // Frames keep coming until it takes input, even once it is in place.
                moving |= s.entering();
            }
            // The finger holds the top screen's shift during a predictive back.
            if !(gesture && top == Some(i)) {
                moving |= s.settle_shift(dt, px);
            }
        }
        let mut removed = Vec::new();
        self.screens.retain(|s| {
            // Its x is `w × (1 − e + s)`: within half a dp of the end edge (or past it), out.
            let out = s.exiting && s.is_gone(w);
            if out {
                removed.push(s.id);
            }
            !out
        });
        (moving, removed)
    }

    /// The opacity of screen `id`'s page (1 when it is not on the stack).
    fn opacity_of(&self, id: u64) -> f32 {
        self.screens
            .iter()
            .find(|s| s.id == id)
            .map_or(1.0, Screen::opacity)
    }

    /// How each screen is drawn, bottom first.
    ///
    /// A screen at x `w × (1 − e + s)` shifts the one below it by `−25% × cover` and dims it
    /// by `0.3 × cover`. Screens below the highest one at rest are covered by it: they are
    /// parked wholly outside the navigator's clip, so they are neither painted nor hit (and
    /// stay alive).
    fn looks(&self) -> Vec<(u64, Look)> {
        let w = self.width;
        let top = self.top();
        let tracking = |i: usize| self.gesture.is_some() && top == Some(i);
        let rest = (0..self.screens.len())
            .rev()
            .find(|&i| self.screens[i].at_rest() && !tracking(i));
        self.screens
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let above = self.screens.get(i + 1).map_or(0.0, Screen::cover);
                let look = if rest.is_some_and(|r| i < r) {
                    Look {
                        x: -(w + 1.0),
                        dim: 0.0,
                        blocking: true,
                        hidden: true,
                    }
                } else {
                    let hidden = top != Some(i);
                    Look {
                        x: finite(w * s.place() - UNDER_SHIFT * w * above),
                        dim: DIM * above,
                        blocking: hidden || s.entering(),
                        hidden,
                    }
                };
                (s.id, look)
            })
            .collect()
    }
}

/// Moves `x` towards `target` by at most `step`; returns whether it still has to move.
fn ramp_to(x: &mut f32, target: f32, step: f32) -> bool {
    let left = target - *x;
    if left.abs() <= step {
        *x = target;
        false
    } else {
        *x += step.copysign(left);
        true
    }
}

/// Springs `x` (velocity `v`) towards `target` by `dt` ms (`px` physical pixels per unit);
/// returns whether it still moves.
///
/// It is settled, and snaps to `target`, by the half-pixel rule of
/// [`spring_toward`](crate::settle::spring_toward): it is under
/// [`SETTLE_PX`](crate::settle::SETTLE_PX) from the target and a frame of `dt` ms moves it by
/// less than that at its speed. `dt` is the display's frame interval, so the rule follows its
/// refresh rate. [`SpringConfig::is_settled`] (0.01 dp) keeps a push asking for frames for a
/// third of its length after its last visible pixel.
fn spring_to(x: &mut f32, v: &mut f32, target: f32, dt: f32, px: f32) -> bool {
    spring_toward(SPRING, x, v, target, (dt, dt), px)
}

/// How the navigator draws the dim of a screen below another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DimDraw {
    /// The page's colours are darkened as they are drawn ([`Visual::darken`]): no layer is drawn.
    Darken,
    /// A translucent black layer is drawn over the page, black at `round(dim × 255)` of 255: the
    /// renderer blends every pixel it covers.
    Blend,
}

/// The navigator's state, shared by its handle, view, handler and ticker.
struct Shared {
    /// How the dim of a covered screen is drawn.
    dim_draw: DimDraw,
    stack: RefCell<Stack>,
    /// Builds the root screen, given the navigator's own handle. Taken when it runs: it runs
    /// once, even if it panics.
    root: RefCell<Option<RootBuilder>>,
    /// Pushed screens not built yet.
    pending: RefCell<HashMap<u64, Factory>>,
    next_id: Cell<u64>,
    /// The screens' ids, bottom first: the navigator's keyed children.
    keys: Signal<Vec<u64>>,
    can_pop: Signal<bool>,
    /// Each built screen's look and opacity.
    looks: RefCell<HashMap<u64, ScreenSignals>>,
    /// The app's focus, once the view is built.
    focus: Cell<Option<Signal<Option<ElementId>>>>,
    /// The app's [`Env::reduce_motion`](framebind_core::Env), once the view is built.
    reduce_motion: Cell<Option<Signal<bool>>>,
    /// Drops a predictive back the host left unended ([`GESTURE_TIMEOUT_MS`]).
    timeout: Cell<Option<Timer>>,
}

impl Shared {
    /// Writes what changed in the stack to the signals.
    fn publish(&self) {
        // The handle's scope was disposed while the view lives on: nothing to write to.
        if !(self.keys.is_alive() && self.can_pop.is_alive()) {
            return;
        }
        let (ids, looks, depth) = {
            let st = self.stack.borrow();
            (st.ids(), st.looks(), st.depth())
        };
        if untrack(|| self.keys.with(|k| *k != ids)) {
            self.keys.set(ids);
        }
        let can_pop = depth > 1;
        if self.can_pop.get_untracked() != can_pop {
            self.can_pop.set(can_pop);
        }
        let signals = self.looks.borrow();
        for (id, look) in looks {
            let Some(&s) = signals.get(&id) else { continue };
            if s.look.try_get_untracked().is_some_and(|l| l != look) {
                s.look.set(look);
            }
            let opacity = self.opacity_of(id);
            if s.opacity.try_get_untracked().is_some_and(|o| o != opacity) {
                s.opacity.set(opacity);
            }
        }
    }

    /// The user touched the app, or it went to the background: a predictive back the host
    /// left unended is over ([`Stack::drop_gesture`]), and its timeout goes with it.
    fn drop_gesture(&self, motion: Ticker) {
        self.cancel_timeout();
        // The handle's scope is gone: nothing to spring back.
        if !self.keys.is_alive() {
            return;
        }
        let dropped = self.stack.borrow_mut().drop_gesture();
        self.spring_back(dropped, motion);
    }

    /// Cancels the timeout of a held predictive back, if one is pending: its gesture is gone,
    /// and the timer would hold a scope and ask for a frame for nothing.
    fn cancel_timeout(&self) {
        if let Some(t) = self.timeout.take() {
            t.cancel();
        }
    }

    /// A held predictive back went quiet for [`GESTURE_TIMEOUT_MS`] ([`Stack::drop_held`]).
    fn time_out(&self, motion: Ticker) {
        self.timeout.set(None);
        if !self.keys.is_alive() {
            return;
        }
        let dropped = self.stack.borrow_mut().drop_held();
        self.spring_back(dropped, motion);
    }

    fn spring_back(&self, dropped: bool, motion: Ticker) {
        if dropped {
            self.publish();
            motion.start();
        }
    }

    /// Drops what is left of screens that are gone before they were built.
    fn forget(&self, ids: &[u64]) {
        let dropped: Vec<Factory> = {
            let mut pending = self.pending.borrow_mut();
            ids.iter().filter_map(|id| pending.remove(id)).collect()
        };
        // User closures drop with no borrow held.
        drop(dropped);
    }

    fn look_of(&self, id: u64) -> Look {
        let looks = self.stack.borrow().looks();
        looks.into_iter().find(|&(i, _)| i == id).map_or(
            Look {
                x: 0.0,
                dim: 0.0,
                blocking: true,
                hidden: true,
            },
            |(_, l)| l,
        )
    }

    fn opacity_of(&self, id: u64) -> f32 {
        self.stack.borrow().opacity_of(id)
    }

    /// Tells the stack whether the transition about to start is the reduced one. The setting
    /// is read untracked, here, where a push, a pop or a predictive back starts, so a change
    /// while a transition runs waits for the next one. Before the view is built there is no
    /// setting to read: the usual motion.
    fn read_reduce_motion(&self) {
        let reduced = self
            .reduce_motion
            .get()
            .and_then(|s| s.try_get_untracked())
            .unwrap_or(false);
        self.stack.borrow_mut().set_reduced(reduced);
    }

    /// Builds screen `id` in the current scope (its own); the root screen gets `nav`.
    ///
    /// A slot that passes input through holds the page and moves it; the page is opaque with
    /// square corners (the theme background) and holds the screen and a shield. The page's
    /// [`Visual::darken`] dims the screen below another: the colours of the page and of all it
    /// paints are darkened as they are drawn, with no black layer over it (such a layer would make
    /// the renderer blend every pixel it covers). `darken` matches such a layer (equal at flat
    /// pixels, within one level at antialiased ones) only for an opaque page with square corners,
    /// which is why the page is one. The shield paints
    /// nothing and, while the screen is not the top one, takes its input. With
    /// [`DimDraw::Blend`] the page is not darkened and the shield paints the black layer instead.
    fn build_screen(self: &Rc<Self>, cx: &mut BuildCx, id: u64, nav: Navigator) -> ElementId {
        let view = if id == ROOT {
            // Taken before it runs, so no borrow is held while user code runs, and a root
            // that panicked is not called again (the navigator then builds an empty root).
            let root = self.root.borrow_mut().take();
            root.map(|build| build(nav))
        } else {
            // A screen whose build panicked is built again empty: its builder ran once.
            let factory = self.pending.borrow_mut().remove(&id);
            factory.map(|f| f())
        };
        let slot = cx.element();
        let page = cx.element();
        let content = match view {
            Some(v) => v.build(cx),
            None => cx.element(),
        };
        let shield = cx.element();
        cx.set_children(page, &[content, shield]);
        cx.set_children(slot, &[page]);
        for e in [slot, page, shield] {
            cx.bind_layout(e, fill_parent);
        }
        let look = signal(self.look_of(id));
        let opacity = signal(self.opacity_of(id));
        let source = theme_source(cx);
        let dim_draw = self.dim_draw;
        cx.bind_visual(page, move || {
            let page = Visual::default()
                .background(source.get().colors.background)
                .opacity(opacity.get());
            match dim_draw {
                DimDraw::Darken => page.darken(look.get().dim),
                DimDraw::Blend => page,
            }
        });
        if dim_draw == DimDraw::Blend {
            bind_black_layer(cx, shield, look);
        }
        self.looks
            .borrow_mut()
            .insert(id, ScreenSignals { look, opacity });
        let sh = Rc::clone(self);
        on_cleanup(move || {
            sh.looks.borrow_mut().remove(&id);
        });
        cx.bind_transform(slot, move || Transform::translate(look.get().x, 0.0));
        // Only the top screen is read: one covered, parked or sliding out is not there for a
        // screen reader, as it is not for touch.
        cx.bind_semantics(slot, move || Semantics {
            hidden: look.get().hidden,
            ..Semantics::default()
        });
        cx.set_pass_through(slot, true);
        cx.bind_pass_through(shield, move || !look.get().blocking);
        slot
    }
}

/// Paints `shield` black at the alpha of the dim in `look`: the translucent layer of
/// [`DimDraw::Blend`].
fn bind_black_layer(cx: &mut BuildCx, shield: ElementId, look: Signal<Look>) {
    cx.bind_visual(shield, move || {
        let alpha = (look.get().dim * 255.0).round().clamp(0.0, 255.0) as u8;
        Visual::default().background((alpha > 0).then_some(Rgba(0, 0, 0, alpha)))
    });
}

/// A handle to a [`navigator`]: `Copy`; it dies with the scope that made it. On a dead one
/// the methods do nothing (`pop` is false, `depth` 0). Like signals, it is used inside the
/// runtime (handlers, effects, [`App::update`](framebind_core::App::update)): a handle kept
/// past its `App` is dead, and a call on it there panics, as a call on any reactive handle
/// outside the runtime does.
///
/// It stays on the UI thread: it is neither `Send` nor `Sync`.
///
/// ```compile_fail,E0277
/// fn send<T: Send>() {}
/// send::<framebind_widgets::Navigator>();
/// ```
///
/// ```compile_fail,E0277
/// fn sync<T: Sync>() {}
/// sync::<framebind_widgets::Navigator>();
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Navigator {
    shared: Signal<Rc<Shared>>,
    can_pop: Signal<bool>,
    motion: Ticker,
}

impl Navigator {
    fn shared(&self) -> Option<Rc<Shared>> {
        untrack(|| self.shared.try_with(Rc::clone))
    }

    /// Pushes a screen: `screen` runs once, when the screen is built (in the next flush), in
    /// the screen's own scope, and gives any view (a `Box<dyn View>` works too, as it is a
    /// view). It slides in from the end edge with a [`SpringConfig::SNAPPY`]
    /// spring while the screen below shifts a quarter of the width towards the start and dims.
    /// The slide ends, and frames stop, once the screen is under half a physical pixel from its
    /// place and moves under half a pixel per frame; it then snaps to its place.
    /// It takes input once it has been on the stack for 150 ms (of frames), still sliding in:
    /// the second tap of a double tap on whatever pushed it must not land on it. A screen
    /// still sliding out of a pop goes at once. The focus is cleared (the keyboard hides), so
    /// typing never reaches a field the new screen covers. A predictive back in progress ends
    /// for the navigator (see [`navigator`]).
    ///
    /// While [`Env::reduce_motion`](framebind_core::Env::reduce_motion) is true (read when the
    /// push starts) the screen does not slide: it fades in over 150 ms, in place, over the
    /// screen below, which stays where it is and is not dimmed. A fade that has begun ends as
    /// a fade, and a slide as a slide, if the setting changes meanwhile.
    pub fn push<V: View + 'static>(&self, screen: impl FnOnce() -> V + 'static) {
        let Some(sh) = self.shared() else { return };
        if let Some(focus) = sh.focus.get()
            && focus.try_get_untracked().flatten().is_some()
        {
            focus.set(None);
        }
        let id = sh.next_id.get();
        sh.next_id.set(id + 1);
        let factory: Factory = Box::new(move || Box::new(screen()));
        sh.pending.borrow_mut().insert(id, factory);
        sh.read_reduce_motion();
        let (removed, interrupted) = sh.stack.borrow_mut().push(id);
        if interrupted {
            sh.cancel_timeout();
        }
        sh.forget(&removed);
        sh.publish();
        self.motion.start();
    }

    /// Pops the top screen: it slides out towards the end edge (the reverse of a push, from
    /// wherever it is: one still sliding in turns round) and its scope is disposed once it is
    /// out. It ignores input from now on. A predictive back in progress ends for the navigator
    /// (see [`navigator`]). False on the root screen, which is never popped.
    ///
    /// While [`Env::reduce_motion`](framebind_core::Env::reduce_motion) is true (read when the
    /// pop starts) the screen does not slide out: it fades out over 150 ms, in place, and the
    /// screen below is not shifted or dimmed. A screen still moving from an earlier push or
    /// pop turns round in the motion it began with.
    pub fn pop(&self) -> bool {
        let Some(sh) = self.shared() else {
            return false;
        };
        sh.read_reduce_motion();
        let (popped, interrupted) = sh.stack.borrow_mut().pop();
        if interrupted {
            sh.cancel_timeout();
        }
        if popped {
            sh.publish();
            self.motion.start();
        }
        popped
    }

    /// The screens on the stack, the root included; a screen sliding out of a pop no longer
    /// counts.
    pub fn depth(&self) -> usize {
        self.shared().map_or(0, |sh| sh.stack.borrow().depth())
    }

    /// Whether a pop (or a back) would pop a screen: [`Navigator::depth`] is above 1.
    pub fn can_pop(&self) -> Signal<bool> {
        self.can_pop
    }
}

/// A screen stack: `root` builds the root screen, and [`Navigator::push`] and
/// [`Navigator::pop`] change the stack. `root` receives the navigator's own handle, the same
/// one `navigator` returns, so the root screen can push. It is an `FnOnce` (it may move what
/// it captured) and runs once, when the navigator's view builds the root screen; a push during
/// that run is applied (the pushed screen is on top at the first frame), and a pop is refused,
/// as on the root screen at any time. What it captured is dropped when it returns: a value that
/// must live with the navigator belongs in the view it returns or its scope. If `root` panics,
/// the panic reaches the caller as any build's does, `root` is not called again, the root
/// screen stays empty, and the navigator lives on: it still pushes. Call `navigator` inside
/// the runtime (in a root builder or a view); the handle belongs to the current scope.
///
/// - The navigator takes the space its parent gives it and asks for nothing itself
///   (`flex: 1 1 0`, as a scroll view does), and clips its screens. Each screen gets an
///   opaque page in the theme background, as wide and tall as the navigator; give a
///   screen's root `grow` to fill the height.
/// - Only the top screen takes input. A screen covered by another, or sliding out, ignores it
///   (a shield over it takes the touch); a screen sliding in takes it once it has been on the
///   stack for 150 ms, so a double tap on what pushed it does not tap it.
/// - Covered screens stay built (their state survives) but are parked outside the clip once
///   a screen at rest covers them, so they are neither painted nor hit; layout still runs.
/// - Accessibility services see only the top screen, as a group of its content: a screen
///   covered (even by one still sliding in), parked or sliding out is hidden from them.
/// - The view registers the app's back handler ([`BuildCx::on_back`]), enabled while
///   [`Navigator::can_pop`]:
///   - `Started` starts a predictive back on the top screen; a push in progress carries on
///     under it. `Progress` moves the screen towards the end edge (for a swipe from the left
///     edge; towards the start from the right one) by up to 8% of the width, with the screen
///     below showing dimmed; a gesture with no edge does not move it. A `Progress` with no
///     `Started` starts one from the left edge, or from the edge of a gesture the timeout
///     dropped.
///   - `Cancelled` springs it back. `Invoked` pops from where it is, without a jump: a screen
///     still sliding in turns round where it is.
///   - A [`Navigator::push`] or [`Navigator::pop`] during a gesture ends it for the navigator:
///     the gesture was for the screen that was on top, so its remaining `Progress`,
///     `Cancelled` and `Invoked` are swallowed (handled, true: the platform does not act on
///     them either) until the next `Started`.
///   - A gesture the host never ends (no `Cancelled` or `Invoked`) is dropped, and the screen
///     springs back, at the next touch on the app or when the app goes to the background
///     ([`Env::foreground`](framebind_core::Env)); the rest of an interrupted one is no longer
///     swallowed then. A held one also springs back 5 s after its last event, but only the
///     shift goes: a later `Progress` goes on from the same edge, and the end of an
///     interrupted one is still swallowed.
///   - With [`Env::reduce_motion`](framebind_core::Env::reduce_motion) true when the gesture
///     starts, the screen below is neither shifted nor dimmed, a `Cancelled` returns the top
///     screen in a straight line of at most 150 ms, and an `Invoked` fades it out over 150 ms
///     where the finger left it.
///   - On the root screen every event is not handled (false): the platform's turn. The rest
///     of a gesture interrupted by a pop down to the root is still swallowed.
///
/// During a predictive back the top screen is not scaled down: it only shifts, and the area it
/// uncovers shows the screen below or the background.
///
/// ```
/// use framebind_core::View;
/// use framebind_widgets::{Navigator, button, navigator, scaffold, text, top_bar};
///
/// fn app() -> impl View {
///     let (_nav, screens) = navigator(home);
///     screens
/// }
///
/// fn home(nav: Navigator) -> impl View {
///     // One child is a tuple of one.
///     scaffold((button("Open").on_tap(move || nav.push(move || details(nav))),))
///         .top_bar(top_bar("Home"))
/// }
///
/// fn details(nav: Navigator) -> impl View {
///     scaffold((text("The second screen"),)).top_bar(top_bar("Details").back(nav))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`signal`] does.
pub fn navigator<V: View + 'static>(
    root: impl FnOnce(Navigator) -> V + 'static,
) -> (Navigator, impl View) {
    navigator_drawing(root, DimDraw::Darken)
}

/// For lab builds that compare how the dim is drawn; apps use [`navigator`]. The same navigator
/// as [`navigator`] except that the screen below another is not darkened: a translucent black
/// layer is drawn over it, black at `round(dim × 255)` of 255, which makes the renderer blend
/// every pixel the layer covers and costs more than the darkened page. Its motion, input and
/// frames at rest are those of [`navigator`]. It is not covered by the crate's compatibility
/// promises and may be removed.
#[doc(hidden)]
pub fn navigator_with_blended_dim<V: View + 'static>(
    root: impl FnOnce(Navigator) -> V + 'static,
) -> (Navigator, impl View) {
    navigator_drawing(root, DimDraw::Blend)
}

fn navigator_drawing<V: View + 'static>(
    root: impl FnOnce(Navigator) -> V + 'static,
    dim_draw: DimDraw,
) -> (Navigator, NavigatorView) {
    let keys = signal(vec![ROOT]);
    let can_pop = signal(false);
    let shared = Rc::new(Shared {
        dim_draw,
        stack: RefCell::new(Stack::new(ROOT)),
        root: RefCell::new(Some(Box::new(move |nav| Box::new(root(nav))))),
        pending: RefCell::new(HashMap::new()),
        next_id: Cell::new(ROOT + 1),
        keys,
        can_pop,
        looks: RefCell::new(HashMap::new()),
        focus: Cell::new(None),
        reduce_motion: Cell::new(None),
        timeout: Cell::new(None),
    });
    let sh = Rc::clone(&shared);
    let motion = ticker(move |dt_ms| {
        let (moving, removed) = sh.stack.borrow_mut().step(dt_ms);
        sh.forget(&removed);
        sh.publish();
        moving
    });
    let nav = Navigator {
        shared: signal(shared),
        can_pop,
        motion,
    };
    (nav, NavigatorView { nav })
}

/// The view [`navigator`] returns.
struct NavigatorView {
    nav: Navigator,
}

impl View for NavigatorView {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let nav = self.nav;
        let container = cx.element();
        let Some(sh) = nav.shared() else {
            return container;
        };
        // `flex: 1 1 0`, as a scroll view's viewport.
        cx.bind_layout(container, || LayoutStyle {
            grow: 1.0,
            shrink: 1.0,
            basis: Dimension::Dp(0.0),
            ..LayoutStyle::default()
        });
        let source = theme_source(cx);
        sh.focus.set(Some(cx.env().focus));
        sh.reduce_motion.set(Some(cx.env().reduce_motion));
        cx.bind_visual(container, move || {
            Visual::default()
                .background(source.get().colors.background)
                .clip(true)
        });

        let frame = cx.frame_signal(container);
        let scale = cx.env().scale;
        let s = Rc::clone(&sh);
        effect(move || {
            let w = frame.get().w;
            {
                let mut stack = s.stack.borrow_mut();
                stack.set_width(w);
                stack.set_scale(scale.get());
            }
            s.publish();
        });

        bind_back(cx, container, &sh, nav);

        // A gesture the host never ended is over once the user touches the app (the system
        // keeps the touches of a back gesture to itself) or the app leaves the screen.
        let (press, foreground) = (cx.env().press, cx.env().foreground);
        let s = Rc::clone(&sh);
        effect(move || {
            press.get();
            foreground.get();
            untrack(|| s.drop_gesture(nav.motion));
        });

        let keys = sh.keys;
        cx.bind_keyed_children(
            container,
            // Without the handle's scope there is no stack: the screens go.
            move || keys.try_get().unwrap_or_default(),
            move |cx, &id| sh.build_screen(cx, id, nav),
        );
        container
    }
}

/// The navigator's back handler on `container`, enabled while it can pop.
fn bind_back(cx: &mut BuildCx, container: ElementId, sh: &Rc<Shared>, nav: Navigator) {
    let s = Rc::clone(sh);
    cx.on_back(container, nav.can_pop, move |e| {
        // The handle's scope is gone: there is no stack to go back in.
        if !s.keys.is_alive() {
            return false;
        }
        s.read_reduce_motion();
        let (handled, held) = {
            let mut stack = s.stack.borrow_mut();
            (stack.back(e), stack.gesture.is_some())
        };
        s.publish();
        if handled {
            nav.motion.start();
        }
        // Each event restarts the wait for the gesture's end.
        s.cancel_timeout();
        if held {
            let sh = Rc::clone(&s);
            s.timeout.set(Some(after(GESTURE_TIMEOUT_MS, move || {
                sh.time_out(nav.motion);
            })));
        }
        handled
    });
}

#[cfg(test)]
mod tests;
