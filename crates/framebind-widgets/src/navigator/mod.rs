//! The navigator: a stack of screens with animated pushes and pops and predictive back.
//!
//! Each screen is a keyed child, so it keeps its state while others cover it. A transition moves
//! screens by a paint transform and needs no layout.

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

/// For pushes, pops and the return of a cancelled predictive back.
const SPRING: SpringConfig = SpringConfig::SNAPPY;
/// How far the screen below a pushed one shifts towards the start, as a share of the width.
const UNDER_SHIFT: f32 = 0.25;
/// How much the screen below a pushed one is darkened, for [`Visual::darken`].
const DIM: f32 = 0.3;
/// How far a full predictive back moves the top screen, as a share of the width.
const BACK_SHIFT: f32 = 0.08;
/// A screen that slides out is gone this close to the end edge.
const OUT_DP: f32 = 0.5;
const ROOT: u64 = 0;
/// How long a pushed screen ignores input. The second tap of a double tap would otherwise land on
/// it.
const ENTER_BLOCK_MS: f32 = 150.0;
/// A predictive back without an event for this long is dropped, as the platform never ended it.
const GESTURE_TIMEOUT_MS: u32 = 5_000;
/// How long a transition takes with reduce motion: a fade in place.
const REDUCED_MS: f32 = 150.0;

type Factory = Box<dyn FnOnce() -> Box<dyn View>>;
type RootBuilder = Box<dyn FnOnce(Navigator) -> Box<dyn View>>;

/// How one screen is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    /// In dp.
    x: f32,
    /// From 0 to [`DIM`].
    dim: f32,
    /// Takes no input: not the top screen, or pushed just now.
    blocking: bool,
    /// Hidden from screen readers: not the top screen. A screen just pushed is visible to them at
    /// once.
    hidden: bool,
}

/// The signals that a screen's page follows. The opacity is separate because it changes only with
/// reduce motion.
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
    /// The velocity of `e` per second.
    ev: f32,
    /// The shift of a predictive back. Positive is towards the end edge.
    s: f32,
    sv: f32,
    /// Popped, and on its way out.
    exiting: bool,
    /// In ms of frames, counted up to [`ENTER_BLOCK_MS`].
    age_ms: f32,
    /// Fades by `e` in place of sliding, and neither shifts nor dims the screen below. Fixed when
    /// the screen starts to move, so a transition ends as it began.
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

    /// Takes the setting for a screen that starts to move from rest.
    fn begin(&mut self, reduced: bool) {
        if self.at_rest() {
            self.reduced = reduced;
        }
    }

    /// The place as a share of the width: 0 in place, 1 just past the end edge.
    fn place(&self) -> f32 {
        if self.reduced {
            self.s
        } else {
            1.0 - self.e + self.s
        }
    }

    fn opacity(&self) -> f32 {
        if self.reduced && self.e.is_finite() {
            self.e.clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    /// Moves `e` towards `target` and returns whether it still moves.
    fn move_in_or_out(&mut self, target: f32, dt: f32, px: f32) -> bool {
        if self.reduced {
            self.ev = 0.0;
            ramp_to(&mut self.e, target, dt / REDUCED_MS)
        } else {
            spring_to(&mut self.e, &mut self.ev, target, dt, px)
        }
    }

    /// Returns the predictive-back shift to 0 and returns whether it still moves. With reduce
    /// motion a screen on its way out stays where the finger left it while it fades.
    fn settle_shift(&mut self, dt: f32, px: f32) -> bool {
        if !self.reduced {
            return spring_to(&mut self.s, &mut self.sv, 0.0, dt, px);
        }
        self.sv = 0.0;
        !self.exiting && ramp_to(&mut self.s, 0.0, dt * BACK_SHIFT / REDUCED_MS)
    }

    /// Whether a popped screen has gone.
    fn is_gone(&self, width: f32) -> bool {
        if self.reduced {
            self.e <= 0.0
        } else {
            (self.e - self.s) * width <= OUT_DP
        }
    }

    /// Pushed just now, and takes no input yet.
    fn entering(&self) -> bool {
        self.age_ms < ENTER_BLOCK_MS
    }

    fn at_rest(&self) -> bool {
        !self.exiting && self.e == 1.0 && self.ev == 0.0 && self.s == 0.0 && self.sv == 0.0
    }

    /// How much of the screen below is covered, 0 to 1. It includes the shift of a predictive back,
    /// so nothing jumps on a pop.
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

/// The stack and its motion, without signals.
#[derive(Debug)]
struct Stack {
    /// Bottom first. Screens on their way out are always on top.
    screens: Vec<Screen>,
    /// The edge of the predictive back that holds the top screen.
    gesture: Option<BackEdge>,
    /// A push or a pop ended the gesture in progress. Its remaining events were meant for another
    /// screen and are swallowed until the next `Started`.
    interrupted: bool,
    /// The edge of the last `Started` until its gesture ends, for a `Progress` that comes after the
    /// timeout.
    last_edge: Option<BackEdge>,
    /// In dp. 0 before the first layout.
    width: f32,
    /// Physical pixels per dp.
    scale: f32,
    /// Reduce motion. Set it before each call that can start a transition.
    reduced: bool,
}

impl Stack {
    fn new(root: u64) -> Stack {
        Stack {
            screens: vec![Screen {
                // Nothing pushed the root under a finger.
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

    /// The top screen that is not on its way out.
    fn top(&self) -> Option<usize> {
        self.screens.iter().rposition(|s| !s.exiting)
    }

    /// The number of screens that are not on their way out.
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

    /// Ends a predictive back because the stack changed. Returns whether there was one, whose
    /// timeout then has to be cancelled.
    fn interrupt(&mut self) -> bool {
        let took = self.gesture.take().is_some();
        if took {
            self.interrupted = true;
        }
        took
    }

    /// Drops a gesture that the platform never ended, once it is over for certain. Returns whether
    /// there was one.
    fn drop_gesture(&mut self) -> bool {
        let held = self.gesture.take().is_some() || self.interrupted;
        self.interrupted = false;
        self.last_edge = None;
        held
    }

    /// Drops a gesture that has been quiet for [`GESTURE_TIMEOUT_MS`]. The finger may only be
    /// resting, so the edge is kept and an interrupted gesture stays interrupted. Returns whether
    /// there was one.
    fn drop_held(&mut self) -> bool {
        self.gesture.take().is_some()
    }

    /// Pushes screen `id`. Screens still on their way out go at once, and their ids are returned.
    /// The flag says whether a gesture was interrupted.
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

    /// Pops for the app. Returns whether it popped and whether it interrupted a gesture.
    fn pop(&mut self) -> (bool, bool) {
        let popped = self.pop_top();
        (popped, popped && self.interrupt())
    }

    /// Starts moving the top screen out from where it is. False on the root screen.
    fn pop_top(&mut self) -> bool {
        if self.depth() <= 1 {
            return false;
        }
        let Some(top) = self.top() else { return false };
        let s = &mut self.screens[top];
        s.begin(self.reduced);
        s.exiting = true;
        // Momentum of a push would first carry the screen further in.
        s.ev = s.ev.min(0.0);
        true
    }

    /// False when the event is the platform's, on the root screen.
    fn back(&mut self, e: BackEvent) -> bool {
        if self.interrupted {
            match e {
                BackEvent::Started { .. } => self.interrupted = false,
                // Handled, or the platform would act on it, which on the root screen leaves the
                // app.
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
                // A push in progress goes on under the finger.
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
                // Goes on from the last known edge after a timeout or a lost `Started`.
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
                    // A gesture without an edge does not shift the screen.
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

    /// Steps every screen. Returns whether any still moves, and the ids of those that are gone.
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
                // Frames go on until it takes input, even once it is in place.
                moving |= s.entering();
            }
            // The finger holds the top screen's shift.
            if !(gesture && top == Some(i)) {
                moving |= s.settle_shift(dt, px);
            }
        }
        let mut removed = Vec::new();
        self.screens.retain(|s| {
            let out = s.exiting && s.is_gone(w);
            if out {
                removed.push(s.id);
            }
            !out
        });
        (moving, removed)
    }

    /// 1 when it is not on the stack.
    fn opacity_of(&self, id: u64) -> f32 {
        self.screens
            .iter()
            .find(|s| s.id == id)
            .map_or(1.0, Screen::opacity)
    }

    /// How each screen is drawn, bottom first. The screens below one at rest are parked outside the
    /// navigator's clip, so they are neither painted nor hit.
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

/// Moves `x` by at most `step` and returns whether it still has to move.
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

/// Springs `x` towards `target` and returns whether it still moves. `px` is the number of physical
/// pixels per unit, for the half-pixel rule of [`spring_toward`]. The spring's own rule
/// ([`SpringConfig::is_settled`]) would ask for frames long after the last visible change.
fn spring_to(x: &mut f32, v: &mut f32, target: f32, dt: f32, px: f32) -> bool {
    spring_toward(SPRING, x, v, target, (dt, dt), px)
}

/// How a covered screen is dimmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DimDraw {
    /// Darkens the page's colours as they are drawn ([`Visual::darken`]).
    Darken,
    /// Blends a black layer over the page, which costs the renderer every pixel it covers.
    Blend,
}

/// Shared by the handle, the view and the handlers.
struct Shared {
    dim_draw: DimDraw,
    stack: RefCell<Stack>,
    /// Builds the root screen. Taken before it runs, so it runs once even if it panics.
    root: RefCell<Option<RootBuilder>>,
    pending: RefCell<HashMap<u64, Factory>>,
    next_id: Cell<u64>,
    /// Bottom first: the navigator's keyed children.
    keys: Signal<Vec<u64>>,
    can_pop: Signal<bool>,
    looks: RefCell<HashMap<u64, ScreenSignals>>,
    /// Set once the view is built.
    focus: Cell<Option<Signal<Option<ElementId>>>>,
    /// [`Env::reduce_motion`](framebind_core::Env), set once the view is built.
    reduce_motion: Cell<Option<Signal<bool>>>,
    /// Drops a predictive back that the platform never ended.
    timeout: Cell<Option<Timer>>,
}

impl Shared {
    /// Writes the signals that changed.
    fn publish(&self) {
        // The handle's scope can go before the view.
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

    /// The user touched the app or it went to the background, so any gesture is over.
    fn drop_gesture(&self, motion: Ticker) {
        self.cancel_timeout();
        // The handle's scope can go before the view.
        if !self.keys.is_alive() {
            return;
        }
        let dropped = self.stack.borrow_mut().drop_gesture();
        self.spring_back(dropped, motion);
    }

    /// A pending timer would hold a scope and ask for a frame.
    fn cancel_timeout(&self) {
        if let Some(t) = self.timeout.take() {
            t.cancel();
        }
    }

    /// A gesture was quiet for [`GESTURE_TIMEOUT_MS`].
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

    /// Drops the builders of screens that went before they were built.
    fn forget(&self, ids: &[u64]) {
        let dropped: Vec<Factory> = {
            let mut pending = self.pending.borrow_mut();
            ids.iter().filter_map(|id| pending.remove(id)).collect()
        };
        // The app's closures are dropped with no borrow held.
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

    /// Reads the setting where a transition starts, so a change applies to the next one.
    fn read_reduce_motion(&self) {
        let reduced = self
            .reduce_motion
            .get()
            .and_then(|s| s.try_get_untracked())
            .unwrap_or(false);
        self.stack.borrow_mut().set_reduced(reduced);
    }

    /// Builds screen `id` in its own scope.
    ///
    /// A slot holds the page and moves it. The page is opaque with square corners, for which
    /// [`Visual::darken`] looks the same as a black layer over it. A shield over the content takes
    /// the input while the screen is not the top one.
    fn build_screen(self: &Rc<Self>, cx: &mut BuildCx, id: u64, nav: Navigator) -> ElementId {
        let view = if id == ROOT {
            // Taken first: no borrow is held while the app's code runs, and a root that panicked is
            // not called again.
            let root = self.root.borrow_mut().take();
            root.map(|build| build(nav))
        } else {
            // A screen whose build panicked is built again empty.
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
        // A covered screen is gone for screen readers, as it is for touches.
        cx.bind_semantics(slot, move || Semantics {
            hidden: look.get().hidden,
            ..Semantics::default()
        });
        cx.set_pass_through(slot, true);
        cx.bind_pass_through(shield, move || !look.get().blocking);
        slot
    }
}

/// The black layer of [`DimDraw::Blend`].
fn bind_black_layer(cx: &mut BuildCx, shield: ElementId, look: Signal<Look>) {
    cx.bind_visual(shield, move || {
        let alpha = (look.get().dim * 255.0).round().clamp(0.0, 255.0) as u8;
        Visual::default().background((alpha > 0).then_some(Rgba(0, 0, 0, alpha)))
    });
}

/// A handle to a [`navigator`]. It dies with the scope that made it: then `pop` returns false,
/// `depth` returns 0 and `push` does nothing. Use it inside the runtime, such as in a handler.
///
/// It is neither `Send` nor `Sync`.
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

    /// Pushes a screen. `screen` runs once, in the next flush, in the screen's own scope.
    ///
    /// It slides in from the end edge, or fades in with
    /// [`Env::reduce_motion`](framebind_core::Env::reduce_motion). It takes no input for the first
    /// 150 ms, so that the second tap of a double tap does not land on it. The focus is cleared and
    /// the keyboard hides.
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

    /// Pops the top screen, which slides out, or fades out with
    /// [`Env::reduce_motion`](framebind_core::Env::reduce_motion), and is then dropped. It takes no
    /// input from now on. Returns false on the root screen, which stays.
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

    /// The number of screens on the stack, with the root and without one that is sliding out.
    pub fn depth(&self) -> usize {
        self.shared().map_or(0, |sh| sh.stack.borrow().depth())
    }

    /// Whether there is a screen to pop.
    pub fn can_pop(&self) -> Signal<bool> {
        self.can_pop
    }
}

/// A stack of screens. `root` builds the first one and gets the same handle that is returned, so it
/// can push. [`Navigator::push`] and [`Navigator::pop`] change the stack.
///
/// - The navigator fills the space its parent gives it. Each screen has an opaque background and
///   the size of the navigator: let a screen's root [`grow`](crate::Flex::grow) to fill the height.
/// - Covered screens keep their state. They are not painted, take no input and are hidden from
///   screen readers.
/// - Back pops the top screen. With predictive back the screen follows the finger by up to 8 % of
///   the width, and springs back when the gesture is cancelled. On the root screen Back goes to the
///   platform.
/// - A push or a pop during a back gesture ends it: the rest of the gesture does nothing.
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

/// [`navigator`] with a black layer over covered screens in place of the darkened page. For
/// measurements only, and it may be removed.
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

        // Once the user touches the app or leaves it, any gesture is over. The system keeps the
        // touches of a back gesture to itself.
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
            // Without the handle's scope there is no stack.
            move || keys.try_get().unwrap_or_default(),
            move |cx, &id| sh.build_screen(cx, id, nav),
        );
        container
    }
}

fn bind_back(cx: &mut BuildCx, container: ElementId, sh: &Rc<Shared>, nav: Navigator) {
    let s = Rc::clone(sh);
    cx.on_back(container, nav.can_pop, move |e| {
        // The handle's scope can go before the view.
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
