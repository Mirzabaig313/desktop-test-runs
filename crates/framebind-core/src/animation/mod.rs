//! Animation: the frame clock, springs, tweens, timers and tickers.
//!
//! An animated value is a signal that [`App::frame`](crate::App::frame) writes. Time comes only
//! from the frame times: each frame steps the running animations by the time since the previous
//! one, at most 64 ms. Something started in an event or a frame counts from that time, anything
//! else from the next frame.
//!
//! A frame time that went back or jumped more than 10 s ahead steps by 0. When the clock went back
//! more than 10 s, pending timers move back with it and keep their remaining delay.
//!
//! Everything here belongs to the current scope and ends with it.

mod cubic_bezier;

use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;

use crate::reactive::{
    CallScopes, FOREIGN_HANDLE, Scope, Signal, create_root_scope, current_runtime_id, effect,
    extension, lasting_owner, on_cleanup, owner_disposed, scope_below, signal,
};
use cubic_bezier::cubic_bezier;

const SUBSTEP_NS: i64 = 4_000_000;
/// The most one frame advances an animation.
const MAX_STEP_NS: i64 = 64_000_000;
/// A spring this close to its target and this slow, in units per second, has settled.
const SETTLE_DISTANCE: f64 = 0.01;
const SETTLE_SPEED: f64 = 0.01;
/// A timer due within one 60 Hz frame keeps frames coming, except one set by
/// [`after_without_lead`].
const TIMER_LEAD_NS: i64 = 16_666_667;

/// A step beyond this, or backwards, is a broken clock and not elapsed time.
const TIME_JUMP_NS: i64 = 10_000_000_000;
/// How far ahead of the latest known time an event may be and still anchor timers.
const MAX_IDLE_NS: i64 = 86_400_000_000_000;

/// With these limits every spring settles in bounded time: the decay rate is at least 0.25/s.
const STIFFNESS_RANGE: (f32, f32) = (25.0, 1.0e6);
const DAMPING_RATIO_RANGE: (f32, f32) = (0.05, 10.0);
/// Damping ratios this close to 1 use the critically damped solution. The others divide by a value
/// that goes to 0 there.
const CRITICAL_BAND: f64 = 1e-4;

/// A damped spring with unit mass. A damping ratio of 1 is critically damped, the fastest approach
/// without overshoot. Below 1 it bounces.
///
/// When the spring runs, a stiffness that is not finite or not positive becomes
/// [`SpringConfig::SNAPPY`]'s and a ratio that is not finite or is negative becomes 1. Then the
/// stiffness is clamped to 25..=1e6 and the ratio to 0.05..=10.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SpringConfig {
    /// The spring constant. Higher is faster.
    pub stiffness: f32,
    /// 1 is critically damped. Below 1 it bounces.
    pub damping_ratio: f32,
}

impl SpringConfig {
    /// Fast with no overshoot, for presses, toggles and scroll edges.
    pub const SNAPPY: SpringConfig = SpringConfig {
        stiffness: 700.0,
        damping_ratio: 1.0,
    };
    /// Slower with a hint of overshoot, for larger movements.
    pub const GENTLE: SpringConfig = SpringConfig {
        stiffness: 300.0,
        damping_ratio: 0.85,
    };
    /// A visible bounce.
    pub const BOUNCY: SpringConfig = SpringConfig {
        stiffness: 400.0,
        damping_ratio: 0.6,
    };

    /// A spring with the values as given. They are clamped when the spring runs, as
    /// [`SpringConfig`] describes.
    #[must_use]
    pub const fn new(stiffness: f32, damping_ratio: f32) -> SpringConfig {
        SpringConfig {
            stiffness,
            damping_ratio,
        }
    }

    /// The natural frequency in rad/s and the damping ratio, clamped.
    fn physics(self) -> (f64, f64) {
        let k = if self.stiffness.is_finite() && self.stiffness > 0.0 {
            self.stiffness
        } else {
            SpringConfig::SNAPPY.stiffness
        };
        let zeta = if self.damping_ratio.is_finite() && self.damping_ratio >= 0.0 {
            self.damping_ratio
        } else {
            1.0
        };
        let k = k.clamp(STIFFNESS_RANGE.0, STIFFNESS_RANGE.1);
        let zeta = zeta.clamp(DAMPING_RATIO_RANGE.0, DAMPING_RATIO_RANGE.1);
        (f64::from(k).sqrt(), f64::from(zeta))
    }

    /// Advances a spring by `dt_ms` from `displacement` (its distance from the target) and
    /// `velocity` (units per second). Returns the new displacement and velocity.
    ///
    /// For widgets that run their own motion in a [`ticker`], such as a scroll view that hands a
    /// fling to a spring at its edge. Inputs that are not finite and a negative `dt_ms` count as 0,
    /// and the results are clamped to ±`f32::MAX`.
    pub fn step(self, displacement: f32, velocity: f32, dt_ms: f32) -> (f32, f32) {
        let finite = |v: f32| if v.is_finite() { f64::from(v) } else { 0.0 };
        let (omega, zeta) = self.physics();
        let t = finite(dt_ms).max(0.0) / 1e3;
        let (x, v) = spring_step(finite(displacement), finite(velocity), omega, zeta, t);
        (finite_f32(x), finite_f32(v))
    }

    /// The natural frequency √stiffness in rad/s, after clamping.
    pub fn angular_frequency(self) -> f32 {
        self.physics().0 as f32
    }

    /// Whether a spring at this displacement and velocity has settled: within 0.01 of the target
    /// and slower than 0.01 per second.
    pub fn is_settled(self, displacement: f32, velocity: f32) -> bool {
        f64::from(displacement).abs() < SETTLE_DISTANCE && f64::from(velocity).abs() < SETTLE_SPEED
    }
}

/// A tween's curve, from progress in 0..=1 to eased progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Easing {
    /// Constant speed.
    Linear,
    /// Cubic: fast, then slowing down.
    EaseOut,
    /// Cubic: slow at both ends.
    EaseInOut,
    /// Material's standard curve, cubic-bezier(0.2, 0, 0, 1).
    Standard,
    /// Material's standard accelerate curve, cubic-bezier(0.3, 0, 1, 1).
    StandardAccelerate,
    /// Compose's `FastOutSlowInEasing`, cubic-bezier(0.4, 0, 0.2, 1).
    FastOutSlowIn,
}

impl Easing {
    /// The eased progress at `t`, which is clamped to 0..=1. NaN counts as 0.
    pub fn ease(self, t: f32) -> f32 {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        if t == 0.0 || t == 1.0 {
            return t;
        }
        let t = f64::from(t);
        let eased = match self {
            Easing::Linear => t,
            Easing::EaseOut => 1.0 - (1.0 - t).powi(3),
            Easing::EaseInOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
            Easing::Standard => cubic_bezier(0.2, 0.0, 0.0, 1.0, t),
            Easing::StandardAccelerate => cubic_bezier(0.3, 0.0, 1.0, 1.0, t),
            Easing::FastOutSlowIn => cubic_bezier(0.4, 0.0, 0.2, 1.0, t),
        };
        eased.clamp(0.0, 1.0) as f32
    }
}

/// A timed animation. A duration of 0 jumps straight to the target.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Tween {
    /// The duration in ms.
    pub duration_ms: u32,
    /// The curve the progress follows.
    pub easing: Easing,
}

impl Tween {
    /// A tween of `duration_ms` along `easing`.
    #[must_use]
    pub const fn new(duration_ms: u32, easing: Easing) -> Tween {
        Tween {
            duration_ms,
            easing,
        }
    }
}

/// An animated value, read like a signal. Made by [`spring`] and [`tween`].
///
/// `Copy`. It dies with the scope that made it, and panics when used inside another runtime than
/// its own. The methods that move it are for gestures, for example to hand a fling's velocity to a
/// spring. They do nothing on a dead animation.
#[derive(Clone, Copy, Debug)]
pub struct Animated {
    key: Key,
    value: Signal<f32>,
}

impl Animated {
    /// The current value. Subscribes the running effect or memo.
    ///
    /// # Panics
    ///
    /// When the animation's scope was disposed, or outside
    /// [`Runtime::enter`](crate::Runtime::enter).
    pub fn get(&self) -> f32 {
        self.value.get()
    }

    /// The current value without subscribing.
    ///
    /// # Panics
    ///
    /// As [`Animated::get`].
    pub fn get_untracked(&self) -> f32 {
        self.value.get_untracked()
    }

    /// Whether the animation still exists.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter), or inside another runtime than its own.
    pub fn is_alive(&self) -> bool {
        self.value.is_alive() && clock().state.borrow().anims.get(self.key).is_some()
    }

    /// Whether it is moving, without subscribing. False once dead.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn is_running(&self) -> bool {
        clock()
            .state
            .borrow()
            .anims
            .get(self.key)
            .is_some_and(|a| a.active)
    }

    /// The velocity in units per second, without subscribing. 0 at rest and once dead.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn velocity(&self) -> f32 {
        clock()
            .state
            .borrow()
            .anims
            .get(self.key)
            .map_or(0.0, Anim::velocity)
    }

    /// Jumps to `x` and animates to the target from there. A spring keeps its velocity, and a tween
    /// starts its full duration again. Ignored when `x` is not finite.
    pub fn set_position(&self, x: f32) {
        if !x.is_finite() {
            return;
        }
        let write = clock().with_anim(self.key, |a| a.set_position(f64::from(x)));
        self.write(write.flatten());
    }

    /// Sets a spring's velocity in units per second. Ignored by tweens and when `v` is not finite.
    pub fn set_velocity(&self, v: f32) {
        if !v.is_finite() {
            return;
        }
        clock().with_anim(self.key, |a| a.set_velocity(f64::from(v)));
    }

    /// Ends the motion at the target.
    pub fn snap_to_target(&self) {
        let write = clock().with_anim(self.key, Anim::snap);
        self.write(write.flatten());
    }

    fn write(&self, value: Option<f32>) {
        if let Some(v) = value
            && self.value.is_alive()
        {
            self.value.set(v);
        }
    }
}

/// A spring that follows `target()`. It starts at the first target. When a signal the target reads
/// changes, it moves to the new target and keeps its velocity. A target that is not finite is
/// ignored.
///
/// It settles within 0.01 of the target at less than 0.01 per second, then stops asking for frames.
/// It is stable at any stiffness.
///
/// ```
/// use framebind_core::{
///     BuildCx, ElementId, Signal, SpringConfig, Transform, View, spring,
/// };
///
/// /// `panel`, slid 280 dp to the side while `open` is false.
/// fn drawer(open: Signal<bool>, panel: impl View) -> impl View {
///     move |cx: &mut BuildCx| -> ElementId {
///         let x = spring(
///             move || if open.get() { 0.0 } else { -280.0 },
///             SpringConfig::SNAPPY,
///         );
///         let panel = panel.build(cx);
///         cx.bind_transform(panel, move || Transform::translate(x.get(), 0.0));
///         panel
///     }
/// }
/// ```
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn spring(target: impl Fn() -> f32 + 'static, config: SpringConfig) -> Animated {
    let (omega, zeta) = config.physics();
    animate(
        target,
        Motion::Spring {
            omega,
            zeta,
            x: 0.0,
            v: 0.0,
            target: 0.0,
        },
    )
}

/// A tween that follows `target()`. It starts at the first target. When the target changes, it runs
/// from where it is to the new one over the full duration. A target that is not finite is ignored.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn tween(target: impl Fn() -> f32 + 'static, t: Tween) -> Animated {
    let duration_ns = f64::from(t.duration_ms) * 1e6;
    animate(
        target,
        Motion::Tween {
            duration_ns,
            easing: t.easing,
            from: 0.0,
            to: 0.0,
            elapsed_ns: 0.0,
        },
    )
}

fn animate(target: impl Fn() -> f32 + 'static, motion: Motion) -> Animated {
    let value = signal(0.0_f32);
    if owner_disposed() {
        // `on_cleanup` would never run, so register nothing.
        return Animated {
            key: Key::DEAD,
            value,
        };
    }
    let key = clock().state.borrow_mut().anims.insert(Anim {
        value,
        motion,
        started: false,
        active: false,
        shown: 0.0,
    });
    // An `Anim` holds no user code, so it can drop with the borrow held.
    on_cleanup(move || {
        clock().state.borrow_mut().anims.remove(key);
    });
    let handle = Animated { key, value };
    effect(move || {
        let t = target();
        if !t.is_finite() {
            return;
        }
        let write = clock().with_anim(key, |a| a.retarget(f64::from(t)));
        handle.write(write.flatten());
    });
    handle
}

/// The time of the latest frame in ns on the host's monotonic clock, 0 before the first one.
/// Written once per frame before effects run.
///
/// Reading it tracked runs the reader again in every frame that is drawn, but asks for no frames.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn frame_time() -> Signal<i64> {
    let clock = clock();
    let existing = clock.state.borrow().frame_time;
    if let Some(s) = existing {
        return s;
    }
    let now = clock.state.borrow().frame_ns;
    // A root scope that nobody disposes: the signal lives as long as the runtime.
    let s = create_root_scope().run(|| signal(now));
    clock.state.borrow_mut().frame_time = Some(s);
    s
}

/// Calls `f` once, at the first frame at least `delay_ms` from now. The returned handle can cancel
/// it.
///
/// "Now" is the time of the event or frame being handled. Anywhere else, for example in
/// [`App::update`](crate::App::update), the delay counts from the next frame.
///
/// Timers fire only inside [`App::frame`](crate::App::frame), before the layout. A host schedules a
/// frame for them from [`App::next_deadline_ns`](crate::App::next_deadline_ns). A host that draws
/// no frames, such as Android's in the background, does not run them until the app returns. For
/// work that must go on, use a thread and a [`UiSender`](crate::UiSender), whose values arrive
/// without a frame.
///
/// The timer belongs to the current scope and is dropped with it. Set in a handler or a [`ticker`]
/// call, it belongs to the scope that one was made in, so the next call does not cancel it. The
/// signals that call made may be gone when the timer fires. Use [`Signal::try_set`] and
/// [`Signal::try_get`] on them.
///
/// Signals, effects and tickers that `f` creates live until the next timer of the same scope fires.
///
/// ```
/// use framebind_core::{Signal, after};
///
/// /// Shows a note for two seconds. Call it from a handler.
/// fn flash(shown: Signal<bool>) {
///     shown.set(true);
///     after(2_000, move || {
///         // The screen may be gone by then.
///         let _ = shown.try_set(false);
///     });
/// }
/// ```
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn after(delay_ms: u32, f: impl FnOnce() + 'static) -> Timer {
    after_with_lead(delay_ms, true, f)
}

/// [`after`] that asks for no frame before it is due. For a timer that changes nothing on screen
/// before its deadline.
pub(crate) fn after_without_lead(delay_ms: u32, f: impl FnOnce() + 'static) -> Timer {
    after_with_lead(delay_ms, false, f)
}

fn after_with_lead(delay_ms: u32, lead: bool, f: impl FnOnce() + 'static) -> Timer {
    if owner_disposed() {
        return Timer::new(Key::DEAD);
    }
    // Not the scope of a handler's call: the timer must outlive it.
    let owner = lasting_owner();
    // A scope of its own, disposed when it fires. A long-lived owner would otherwise collect one
    // cleanup per timer.
    let scope = scope_below(owner);
    let delay_ns = i64::from(delay_ms) * 1_000_000;
    let key = {
        let clock = clock();
        let mut state = clock.state.borrow_mut();
        let deadline = state.dispatch_ns.map(|t| t.saturating_add(delay_ns));
        let seq = state.next_timer_seq;
        state.next_timer_seq += 1;
        state.timers.insert(PendingTimer {
            deadline,
            delay_ns,
            lead,
            seq,
            f: Box::new(f),
            owner,
            scope,
        })
    };
    scope.run(|| {
        on_cleanup(move || {
            let removed = clock().state.borrow_mut().timers.remove(key);
            // Dropped with no borrow held: `f` is user code.
            drop(removed);
        })
    });
    Timer::new(key)
}

/// A handle to an [`after`] timer. Dropping it does not cancel the timer. Panics when used inside
/// another runtime than its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Timer {
    key: Key,
    _marker: PhantomData<*const ()>,
}

impl Timer {
    fn new(key: Key) -> Timer {
        Timer {
            key,
            _marker: PhantomData,
        }
    }

    /// Drops the callback without calling it. Does nothing once the timer fired or was cancelled.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn cancel(self) {
        let removed = clock().state.borrow_mut().timers.remove(self.key);
        if let Some(timer) = removed {
            // Frees its scope, then drops `f` with no borrow held.
            timer.scope.dispose();
        }
    }

    /// Whether it has neither fired nor been cancelled.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn is_pending(self) -> bool {
        clock().state.borrow().timers.get(self.key).is_some()
    }
}

/// A callback for every frame, for motion that is not a spring or a tween. It begins stopped. After
/// [`Ticker::start`], `f(dt_ms)` is called in every frame and keeps frames coming until it returns
/// false or [`Ticker::stop`] is called.
///
/// `dt_ms` is the time since the previous call, in 0..=64 ms. For the first call it is the time
/// since the start if that was in an event or a frame, and else 0. Motion in steps can
/// [sleep](Ticker::sleep) between them.
///
/// Tickers run in [`App::frame`](crate::App::frame) after the animations and before effects. One
/// started there is first called in the next frame. They do not run while a host draws no frames,
/// such as Android's in the background. For work that must go on, use a thread and a
/// [`UiSender`](crate::UiSender).
///
/// What a call creates lives until the next call, except an [`after`] timer. `f` is dropped with
/// the scope that made the ticker. A call that panics stops the ticker, and `App::frame` raises the
/// panic after the other tickers ran.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn ticker(mut f: impl FnMut(f32) -> bool + 'static) -> Ticker {
    if owner_disposed() {
        return Ticker::new(Key::DEAD);
    }
    let mut calls = CallScopes::new();
    let f: Rc<RefCell<dyn FnMut(f32) -> bool>> = Rc::new(RefCell::new(move |dt: f32| {
        calls.run(|| f(dt)).unwrap_or(false)
    }));
    add_ticker(f)
}

/// Makes the ticker's slot, freed with the current scope. Not generic, so it is compiled once.
#[inline(never)]
fn add_ticker(f: Rc<RefCell<dyn FnMut(f32) -> bool>>) -> Ticker {
    let key = clock().state.borrow_mut().tickers.insert(TickerSlot {
        f,
        running: false,
        last_ns: None,
        wake_ns: None,
        sleep_from_next_ns: None,
    });
    on_cleanup(move || {
        let removed = clock().state.borrow_mut().tickers.remove(key);
        // Dropped with no borrow held: `f` is user code.
        drop(removed);
    });
    Ticker::new(key)
}

/// A handle to a [`ticker`]. `Copy`. It dies with the scope that made it and panics when used
/// inside another runtime than its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ticker {
    key: Key,
    _marker: PhantomData<*const ()>,
}

impl Ticker {
    fn new(key: Key) -> Ticker {
        Ticker {
            key,
            _marker: PhantomData,
        }
    }

    /// Starts the calls. Does nothing while it runs, asleep included, or once it is dead.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn start(self) {
        let clock = clock();
        let mut s = clock.state.borrow_mut();
        let since = s.dispatch_ns;
        if let Some(t) = s.tickers.get_mut(self.key)
            && !t.running
        {
            t.running = true;
            t.last_ns = since;
            t.wake_ns = None;
            t.sleep_from_next_ns = None;
        }
    }

    /// Stops the calls and drops a [sleep](Ticker::sleep).
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn stop(self) {
        if let Some(t) = clock().state.borrow_mut().tickers.get_mut(self.key) {
            t.running = false;
            t.wake_ns = None;
            t.sleep_from_next_ns = None;
        }
    }

    /// Skips the calls until the first frame at least `delay_ms` from now, for motion that changes
    /// in steps. Call it from the ticker's own callback and return true.
    ///
    /// "Now" is as for [`after`]. While it sleeps, the ticker still [runs](Ticker::is_running) but
    /// asks for no frame. [`App::next_deadline_ns`](crate::App::next_deadline_ns) reports its wake
    /// time. The next call's `dt_ms` is still capped at 64 ms, so read [`frame_time`] for longer
    /// steps.
    ///
    /// A later call replaces the wake time, and [`Ticker::stop`] drops it. Does nothing while the
    /// ticker is stopped or dead.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn sleep(self, delay_ms: u32) {
        let clock = clock();
        let mut s = clock.state.borrow_mut();
        let now = s.dispatch_ns;
        let delay_ns = i64::from(delay_ms) * 1_000_000;
        if let Some(t) = s.tickers.get_mut(self.key)
            && t.running
        {
            match now {
                Some(now) => {
                    t.wake_ns = Some(now.saturating_add(delay_ns));
                    t.sleep_from_next_ns = None;
                }
                None => {
                    t.wake_ns = None;
                    t.sleep_from_next_ns = Some(delay_ns);
                }
            }
        }
    }

    /// [`Ticker::sleep`] until the first frame at or after `wake_ns`, on the clock of
    /// [`frame_time`]. For steps on an exact grid, which a delay in whole ms cannot give. A time in
    /// the past wakes it at the next frame.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn sleep_until(self, wake_ns: i64) {
        if let Some(t) = clock().state.borrow_mut().tickers.get_mut(self.key)
            && t.running
        {
            t.wake_ns = Some(wake_ns);
            t.sleep_from_next_ns = None;
        }
    }

    /// Whether it is started and alive.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn is_running(self) -> bool {
        clock()
            .state
            .borrow()
            .tickers
            .get(self.key)
            .is_some_and(|t| t.running)
    }
}

struct TickerSlot {
    f: Rc<RefCell<dyn FnMut(f32) -> bool>>,
    running: bool,
    /// When it was last called or started. With `None` its next call gets 0.
    last_ns: Option<i64>,
    /// No call before this time while it runs.
    wake_ns: Option<i64>,
    /// A sleep set outside a frame or an event. The next frame turns it into `wake_ns`.
    sleep_from_next_ns: Option<i64>,
}

/// One ticker call due in a frame, taken out of the clock so that it runs with no borrow held.
pub(crate) struct TickerCall {
    key: Key,
    f: Rc<RefCell<dyn FnMut(f32) -> bool>>,
    dt_ms: f32,
}

impl TickerCall {
    /// Calls the ticker. Returns whether it wants to go on.
    pub(crate) fn call(&self) -> bool {
        let Ok(mut f) = self.f.try_borrow_mut() else {
            // Already running. Skip this frame.
            return true;
        };
        f(self.dt_ms)
    }
}

pub(crate) fn clock() -> Rc<Clock> {
    extension::<Clock>()
}

/// The animations and timers of one runtime. No user code runs and no signal is written while it is
/// borrowed.
pub(crate) struct Clock {
    state: RefCell<ClockState>,
}

impl Default for Clock {
    fn default() -> Self {
        let runtime = current_runtime_id();
        Clock {
            state: RefCell::new(ClockState {
                anims: Slots::new(runtime),
                timers: Slots::new(runtime),
                tickers: Slots::new(runtime),
                ..ClockState::default()
            }),
        }
    }
}

#[derive(Default)]
struct ClockState {
    frame_ns: i64,
    /// The time of the last frame or event seen.
    latest_ns: i64,
    /// The time of the frame or event being handled, which new timers count from.
    dispatch_ns: Option<i64>,
    /// The frame time animations were last stepped to, `None` while none runs.
    last_step_ns: Option<i64>,
    anims: Slots<Anim>,
    timers: Slots<PendingTimer>,
    tickers: Slots<TickerSlot>,
    next_timer_seq: u64,
    frame_time: Option<Signal<i64>>,
    /// The scopes timer callbacks run in, one entry per owner of timers. Entries whose owner is
    /// gone are pruned now and then.
    fired: HashMap<Option<Scope>, CallScopes>,
    /// The size at which `fired` is pruned next.
    prune_fired_at: usize,
}

/// The fewest `ClockState::fired` entries worth pruning.
const PRUNE_FIRED_MIN: usize = 16;

impl Clock {
    /// Starts a frame at `now_ns`. A step back or of more than 10 s makes this frame step
    /// animations by 0. Timers and sleeps set since the last frame or event start counting now.
    pub(crate) fn begin_frame(&self, now_ns: i64) {
        let mut s = self.state.borrow_mut();
        let step = now_ns.saturating_sub(s.frame_ns);
        if !(0..=TIME_JUMP_NS).contains(&step) {
            s.last_step_ns = None;
        }
        s.frame_ns = now_ns;
        s.observe(now_ns);
        for t in s.timers.iter_mut() {
            if t.deadline.is_none() {
                t.deadline = Some(now_ns.saturating_add(t.delay_ns));
            }
        }
        for t in s.tickers.iter_mut() {
            if let Some(delay) = t.sleep_from_next_ns.take() {
                t.wake_ns = Some(now_ns.saturating_add(delay));
            }
        }
    }

    pub(crate) fn note_event_time(&self, time_ns: i64) {
        self.state.borrow_mut().observe(time_ns);
    }

    /// Whether timers may count from an event at `time_ns`. Up to a day ahead is plausible, since
    /// an idle app sees no frames. Further ahead or more than 10 s back is a broken or reset clock.
    pub(crate) fn trusts_event_time(&self, time_ns: i64) -> bool {
        let ahead = time_ns.saturating_sub(self.state.borrow().latest_ns);
        (-TIME_JUMP_NS..=MAX_IDLE_NS).contains(&ahead) && time_ns <= i64::MAX - MAX_IDLE_NS
    }

    /// Makes timers count from `time_ns` until the guard drops.
    pub(crate) fn dispatch_at(self: &Rc<Self>, time_ns: i64) -> DispatchGuard {
        let previous = self.state.borrow_mut().dispatch_ns.replace(time_ns);
        DispatchGuard {
            clock: Rc::clone(self),
            previous,
        }
    }

    /// The time of the event or frame being handled.
    pub(crate) fn dispatch_ns(&self) -> Option<i64> {
        self.state.borrow().dispatch_ns
    }

    pub(crate) fn frame_ns(&self) -> i64 {
        self.state.borrow().frame_ns
    }

    #[cfg(test)]
    pub(crate) fn timer_owners(&self) -> usize {
        self.state.borrow().fired.len()
    }

    pub(crate) fn frame_time_signal(&self) -> Option<Signal<i64>> {
        self.state.borrow().frame_time
    }

    /// Whether a frame is wanted: an animation runs, a ticker is awake or due, or a timer is due
    /// within a frame.
    pub(crate) fn wants_frame(&self) -> bool {
        let s = self.state.borrow();
        let soon = s.latest_ns.saturating_add(TIMER_LEAD_NS);
        let timer_due = |t: &PendingTimer| {
            let due_by = if t.lead { soon } else { s.latest_ns };
            t.deadline.unwrap_or(s.latest_ns) <= due_by
        };
        s.anims.iter().any(|a| a.active)
            // A sleeping ticker gets no lead: a step a frame late does not matter, and a frame
            // early is wasted.
            || s.tickers
                .iter()
                .any(|t| t.running && t.wake_ns.is_none_or(|w| w <= s.latest_ns))
            || s.timers.iter().any(timer_due)
    }

    /// Fills `calls` with the ticker calls due in a frame at `now`. The caller reuses the list.
    pub(crate) fn ticker_calls(&self, now: i64, calls: &mut Vec<TickerCall>) {
        let mut s = self.state.borrow_mut();
        calls.clear();
        let runtime = s.tickers.runtime;
        for (i, slot) in s.tickers.slots.iter_mut().enumerate() {
            let Some(t) = slot.value.as_mut().filter(|t| t.running) else {
                continue;
            };
            // Asleep until later.
            if t.wake_ns.is_some_and(|w| w > now) {
                continue;
            }
            t.wake_ns = None;
            let dt_ns = t
                .last_ns
                .map_or(0, |last| now.saturating_sub(last).clamp(0, MAX_STEP_NS));
            t.last_ns = Some(now);
            calls.push(TickerCall {
                key: Key {
                    index: i as u32,
                    generation: slot.generation,
                    runtime,
                },
                f: Rc::clone(&t.f),
                dt_ms: dt_ns as f32 / 1e6,
            });
        }
    }

    /// Stops a ticker that returned false or panicked.
    pub(crate) fn stop_ticker(&self, call: &TickerCall) {
        if let Some(t) = self.state.borrow_mut().tickers.get_mut(call.key) {
            t.running = false;
            t.wake_ns = None;
            t.sleep_from_next_ns = None;
        }
    }

    pub(crate) fn next_deadline_ns(&self) -> Option<i64> {
        self.state.borrow().next_deadline()
    }

    /// The earliest wake time of a sleeping ticker.
    pub(crate) fn next_ticker_wake_ns(&self) -> Option<i64> {
        self.state.borrow().next_ticker_wake()
    }

    /// Timers set after this mark wait for a later frame.
    pub(crate) fn timer_mark(&self) -> u64 {
        self.state.borrow().next_timer_seq
    }

    /// Takes the earliest timer due at `now` that was set before `mark`.
    pub(crate) fn take_due(&self, now: i64, mark: u64) -> Option<PendingTimer> {
        let mut s = self.state.borrow_mut();
        let key = s
            .timers
            .iter_keyed()
            .filter(|(_, t)| t.deadline.is_some_and(|d| d <= now) && t.seq < mark)
            .min_by_key(|(_, t)| (t.deadline, t.seq))
            .map(|(k, _)| k)?;
        s.timers.remove(key)
    }

    /// Steps the running animations to `now` and returns the values to write into their signals.
    pub(crate) fn step(&self, now: i64) -> Vec<(Signal<f32>, f32)> {
        let mut s = self.state.borrow_mut();
        if !s.anims.iter().any(|a| a.active) {
            s.last_step_ns = None;
            return Vec::new();
        }
        let dt = s
            .last_step_ns
            .map_or(0, |last| now.saturating_sub(last).clamp(0, MAX_STEP_NS));
        let mut writes = Vec::new();
        let mut any = false;
        for a in s.anims.iter_mut().filter(|a| a.active) {
            a.advance(dt);
            any |= a.active;
            let shown = finite_f32(a.position());
            if shown != a.shown {
                a.shown = shown;
                writes.push((a.value, shown));
            }
        }
        s.last_step_ns = any.then_some(now);
        writes
    }

    /// Runs `f`, which must not call user code, on the animation `key` if it exists.
    ///
    /// An animation that `f` starts counts from the event or frame being handled, or else from its
    /// first frame. While another animation runs, the shared step base stays, since moving it would
    /// cut that one's step.
    fn with_anim<R>(&self, key: Key, f: impl FnOnce(&mut Anim) -> R) -> Option<R> {
        let mut state = self.state.borrow_mut();
        let s = &mut *state;
        let anim = s.anims.get_mut(key)?;
        let was_active = anim.active;
        let r = f(anim);
        if !was_active && anim.active {
            // With no other one moving, the base is left over from motion that ended between
            // frames.
            let alone = s.anims.iter().filter(|a| a.active).nth(1).is_none();
            if alone || s.last_step_ns.is_none() {
                s.last_step_ns = s.dispatch_ns;
            }
        }
        Some(r)
    }
}

impl ClockState {
    /// The earliest timer deadline or ticker wake time.
    fn next_deadline(&self) -> Option<i64> {
        self.timer_deadline()
            .into_iter()
            .chain(self.ticker_wakes())
            .min()
    }

    fn next_ticker_wake(&self) -> Option<i64> {
        self.ticker_wakes().min()
    }

    /// The wake times of the running tickers that are asleep.
    fn ticker_wakes(&self) -> impl Iterator<Item = i64> + '_ {
        self.tickers
            .iter()
            .filter(|t| t.running)
            // A sleep that waits for a frame to count from is due now, like such a timer.
            .filter_map(|t| t.wake_ns.or(t.sleep_from_next_ns.map(|_| self.latest_ns)))
    }

    /// The earliest timer deadline. A timer that waits for a frame to count from is due now.
    fn timer_deadline(&self) -> Option<i64> {
        self.timers
            .iter()
            .map(|t| t.deadline.unwrap_or(self.latest_ns))
            .min()
    }

    /// Takes `t` as the latest time. More than 10 s back is a clock reset: pending timers and
    /// sleeps move back with it.
    fn observe(&mut self, t: i64) {
        let back = self.latest_ns.saturating_sub(t);
        if back > TIME_JUMP_NS {
            for timer in self.timers.iter_mut() {
                if let Some(d) = &mut timer.deadline {
                    *d = d.saturating_sub(back);
                }
            }
            for ticker in self.tickers.iter_mut() {
                if let Some(w) = &mut ticker.wake_ns {
                    *w = w.saturating_sub(back);
                }
            }
        }
        self.latest_ns = t;
    }
}

/// Restores the previous dispatch time on drop.
pub(crate) struct DispatchGuard {
    clock: Rc<Clock>,
    previous: Option<i64>,
}

impl Drop for DispatchGuard {
    fn drop(&mut self) {
        if let Ok(mut s) = self.clock.state.try_borrow_mut() {
            s.dispatch_ns = self.previous;
        }
    }
}

/// `x` clamped to ±`f32::MAX`.
fn finite_f32(x: f64) -> f32 {
    x.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
}

/// A pending [`after`] timer.
pub(crate) struct PendingTimer {
    /// `None` until a frame gives it a time to count from.
    deadline: Option<i64>,
    delay_ns: i64,
    /// Whether it asks for frames from [`TIMER_LEAD_NS`] before it is due.
    lead: bool,
    seq: u64,
    f: Box<dyn FnOnce()>,
    owner: Option<Scope>,
    scope: Scope,
}

impl PendingTimer {
    /// Calls the callback in a fresh call scope of the timer's owner, once the scope of that
    /// owner's previous timer is disposed.
    pub(crate) fn fire(self) {
        let PendingTimer {
            f, owner, scope, ..
        } = self;
        // The scope's cleanup finds the timer already taken out.
        scope.dispose();
        if owner.is_some_and(|o| !o.is_alive()) {
            // Unreachable: the timer's scope died with its owner and took the timer out.
            return;
        }
        let clock = clock();
        let kept = clock.state.borrow_mut().fired.remove(&owner);
        let mut calls = kept.unwrap_or_else(|| match owner {
            Some(o) => o.run(CallScopes::new),
            None => CallScopes::new(),
        });
        // A panic is caught so that `calls` is kept. Dropped in the unwind, it would run this
        // call's cleanups there.
        let ran = catch_unwind(AssertUnwindSafe(|| calls.run(f)));
        if owner.is_none_or(Scope::is_alive) {
            let dead = {
                let mut s = clock.state.borrow_mut();
                s.fired.insert(owner, calls);
                s.prune_fired()
            };
            // Their scopes went with their owners, so nothing runs as they drop.
            drop(dead);
        }
        if let Err(panic) = ran {
            resume_unwind(panic);
        }
    }
}

impl ClockState {
    /// Takes out the [`ClockState::fired`] entries whose owner is gone, once there are enough
    /// entries.
    fn prune_fired(&mut self) -> Vec<CallScopes> {
        if self.fired.len() < self.prune_fired_at {
            return Vec::new();
        }
        let all = std::mem::take(&mut self.fired);
        let mut dead = Vec::new();
        for (owner, calls) in all {
            if owner.is_none_or(Scope::is_alive) {
                self.fired.insert(owner, calls);
            } else {
                dead.push(calls);
            }
        }
        self.prune_fired_at = (2 * self.fired.len()).max(PRUNE_FIRED_MIN);
        dead
    }
}

struct Anim {
    value: Signal<f32>,
    motion: Motion,
    /// Set by the first target, which it starts at.
    started: bool,
    active: bool,
    /// The value last written to the signal.
    shown: f32,
}

enum Motion {
    Spring {
        omega: f64,
        zeta: f64,
        x: f64,
        v: f64,
        target: f64,
    },
    Tween {
        duration_ns: f64,
        easing: Easing,
        from: f64,
        to: f64,
        elapsed_ns: f64,
    },
}

impl Anim {
    fn position(&self) -> f64 {
        match self.motion {
            Motion::Spring { x, .. } => x,
            Motion::Tween {
                duration_ns,
                easing,
                from,
                to,
                elapsed_ns,
            } => {
                if elapsed_ns >= duration_ns {
                    to
                } else {
                    let p = (elapsed_ns / duration_ns) as f32;
                    from + (to - from) * f64::from(easing.ease(p))
                }
            }
        }
    }

    fn velocity(&self) -> f32 {
        if !self.active {
            return 0.0;
        }
        match self.motion {
            Motion::Spring { v, .. } => finite_f32(v),
            Motion::Tween {
                duration_ns,
                easing,
                from,
                to,
                elapsed_ns,
            } => {
                if elapsed_ns >= duration_ns {
                    return 0.0;
                }
                const H: f32 = 1e-3;
                let p = (elapsed_ns / duration_ns) as f32;
                let (a, b) = ((p - H).max(0.0), (p + H).min(1.0));
                let slope = f64::from(easing.ease(b) - easing.ease(a)) / f64::from(b - a);
                finite_f32((to - from) * slope / (duration_ns / 1e9))
            }
        }
    }

    /// Sets a new target. The first one is where the animation starts. Returns the value to show,
    /// if it changed.
    fn retarget(&mut self, t: f64) -> Option<f32> {
        if !self.started {
            self.started = true;
            match &mut self.motion {
                Motion::Spring { x, target, .. } => (*x, *target) = (t, t),
                Motion::Tween { from, to, .. } => (*from, *to) = (t, t),
            }
            return self.show();
        }
        let current = self.position();
        match &mut self.motion {
            Motion::Spring { target, .. } => {
                if *target == t {
                    return None;
                }
                *target = t;
            }
            Motion::Tween {
                duration_ns,
                from,
                to,
                elapsed_ns,
                ..
            } => {
                if *to == t {
                    return None;
                }
                (*from, *to, *elapsed_ns) = (current, t, 0.0);
                if *duration_ns <= 0.0 {
                    self.active = false;
                    return self.show();
                }
            }
        }
        self.active = true;
        None
    }

    fn set_position(&mut self, p: f64) -> Option<f32> {
        match &mut self.motion {
            Motion::Spring { x, .. } => *x = p,
            Motion::Tween {
                duration_ns,
                from,
                elapsed_ns,
                ..
            } => {
                (*from, *elapsed_ns) = (p, 0.0);
                if *duration_ns <= 0.0 {
                    self.active = false;
                    return self.show();
                }
            }
        }
        self.started = true;
        self.active = true;
        self.show()
    }

    fn set_velocity(&mut self, velocity: f64) {
        if let Motion::Spring { v, .. } = &mut self.motion {
            *v = velocity;
            self.started = true;
            self.active = true;
        }
    }

    fn snap(&mut self) -> Option<f32> {
        match &mut self.motion {
            Motion::Spring { x, v, target, .. } => (*x, *v) = (*target, 0.0),
            Motion::Tween {
                duration_ns,
                elapsed_ns,
                ..
            } => *elapsed_ns = *duration_ns,
        }
        self.active = false;
        self.show()
    }

    /// The current value if it differs from the one shown.
    fn show(&mut self) -> Option<f32> {
        let p = finite_f32(self.position());
        (p != self.shown).then(|| {
            self.shown = p;
            p
        })
    }

    /// Advances by `dt_ns`. With 0, a spring already at rest settles.
    fn advance(&mut self, dt_ns: i64) {
        match &mut self.motion {
            Motion::Spring {
                omega,
                zeta,
                x,
                v,
                target,
            } => {
                let mut left = dt_ns;
                loop {
                    let d = *x - *target;
                    if d.abs() < SETTLE_DISTANCE && v.abs() < SETTLE_SPEED {
                        (*x, *v) = (*target, 0.0);
                        self.active = false;
                        return;
                    }
                    if left <= 0 {
                        return;
                    }
                    let h = left.min(SUBSTEP_NS);
                    left -= h;
                    let (d, nv) = spring_step(d, *v, *omega, *zeta, h as f64 / 1e9);
                    (*x, *v) = (*target + d, nv);
                }
            }
            Motion::Tween {
                duration_ns,
                elapsed_ns,
                ..
            } => {
                *elapsed_ns += dt_ns as f64;
                if *elapsed_ns >= *duration_ns {
                    self.active = false;
                }
            }
        }
    }
}

/// The exact solution of `x'' = −ω²x − 2ζωx'` after `t` seconds, from displacement `x0` and
/// velocity `v0`.
fn spring_step(x0: f64, v0: f64, omega: f64, zeta: f64, t: f64) -> (f64, f64) {
    if (zeta - 1.0).abs() < CRITICAL_BAND {
        let e = (-omega * t).exp();
        let b = v0 + omega * x0;
        ((x0 + b * t) * e, (v0 - omega * b * t) * e)
    } else if zeta < 1.0 {
        let wd = omega * (1.0 - zeta * zeta).sqrt();
        let a = zeta * omega;
        let e = (-a * t).exp();
        let (sin, cos) = (wd * t).sin_cos();
        let x = e * (x0 * cos + (v0 + a * x0) / wd * sin);
        let v = e * (v0 * cos - (a * v0 + omega * omega * x0) / wd * sin);
        (x, v)
    } else {
        let s = (zeta * zeta - 1.0).sqrt();
        // r1 = −ω(ζ − s), written without the cancellation for large ζ.
        let r1 = -omega / (zeta + s);
        let r2 = -omega * (zeta + s);
        let c1 = (v0 - r2 * x0) / (r1 - r2);
        let c2 = x0 - c1;
        let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
        (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
    }
}

/// A generational slot key. Removing a slot's value makes its old keys dead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    index: u32,
    generation: u32,
    runtime: u32,
}

impl Key {
    /// Dead in every runtime: generations start at 1.
    pub(crate) const DEAD: Key = Key {
        index: u32::MAX,
        generation: 0,
        runtime: 0,
    };
}

struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

/// A small generational arena for one runtime's animations, timers and host-fling handles.
pub(crate) struct Slots<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
    runtime: u32,
}

impl<T> Default for Slots<T> {
    fn default() -> Self {
        Slots::new(0)
    }
}

impl<T> Slots<T> {
    pub(crate) fn new(runtime: u32) -> Self {
        Slots {
            slots: Vec::new(),
            free: Vec::new(),
            runtime,
        }
    }

    /// Panics for a key of another runtime, which would otherwise name one of this runtime's slots.
    fn check(&self, key: Key) {
        if key != Key::DEAD && key.runtime != self.runtime {
            panic!("{FOREIGN_HANDLE}");
        }
    }

    pub(crate) fn insert(&mut self, value: T) -> Key {
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            slot.value = Some(value);
            return Key {
                index,
                generation: slot.generation,
                runtime: self.runtime,
            };
        }
        let index = u32::try_from(self.slots.len()).expect("fewer than 2^32 animations");
        self.slots.push(Slot {
            generation: 1,
            value: Some(value),
        });
        Key {
            index,
            generation: 1,
            runtime: self.runtime,
        }
    }

    pub(crate) fn get(&self, key: Key) -> Option<&T> {
        self.check(key);
        self.slots
            .get(key.index as usize)
            .filter(|s| s.generation == key.generation)
            .and_then(|s| s.value.as_ref())
    }

    pub(crate) fn get_mut(&mut self, key: Key) -> Option<&mut T> {
        self.check(key);
        self.slots
            .get_mut(key.index as usize)
            .filter(|s| s.generation == key.generation)
            .and_then(|s| s.value.as_mut())
    }

    pub(crate) fn remove(&mut self, key: Key) -> Option<T> {
        self.check(key);
        let slot = self
            .slots
            .get_mut(key.index as usize)
            .filter(|s| s.generation == key.generation)?;
        let value = slot.value.take()?;
        // Wrapping skips 0, which `Key::DEAD` uses.
        slot.generation = slot.generation.checked_add(1).unwrap_or(1);
        self.free.push(key.index);
        Some(value)
    }

    fn iter(&self) -> impl Iterator<Item = &T> {
        self.slots.iter().filter_map(|s| s.value.as_ref())
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.slots.iter_mut().filter_map(|s| s.value.as_mut())
    }

    fn iter_keyed(&self) -> impl Iterator<Item = (Key, &T)> {
        self.slots.iter().enumerate().filter_map(|(i, s)| {
            s.value.as_ref().map(|v| {
                (
                    Key {
                        index: i as u32,
                        generation: s.generation,
                        runtime: self.runtime,
                    },
                    v,
                )
            })
        })
    }
}

#[cfg(test)]
mod tests;
