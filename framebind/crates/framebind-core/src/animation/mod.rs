//! Animation: the frame clock, springs, tweens and one-shot timers.
//!
//! An animated value is a signal. [`spring`] and [`tween`] return an [`Animated`] handle that
//! reads like one; the value moves only when [`App::frame`](crate::App::frame) steps it, and
//! it asks for frames only while it moves. (The plan had them return a `Memo<f32>`, but a memo
//! must be a pure function of what it reads, and an animated value changes with time. So each
//! animation is runtime-owned state with its own signal that the frame writes.)
//!
//! Time comes only from the frame times given to `App::frame`: each frame steps the running
//! animations by the time since the previous frame, and at most 64 ms (a stalled frame does not
//! throw a spring across the screen). An animation that starts while the clock is idle counts
//! from the time of what is being handled, as a [`Ticker`] does: the event's inside
//! [`App::pointer`](crate::App::pointer), the frame's inside `App::frame`; so its first frame
//! already moves. Started anywhere else (in [`App::update`](crate::App::update)), its first
//! frame steps by 0. Springs integrate in 4 ms substeps (the last one shorter).
//!
//! A broken host clock must not freeze or spin anything. A frame time that went back, or
//! jumped more than 10 s ahead, is taken as the new base: that frame steps by 0. A frame or
//! event time more than 10 s before the previous one moves pending timers back by the same
//! amount, so they keep their remaining delay. The values shown are clamped to ±`f32::MAX`.
//!
//! Everything here belongs to the current scope: disposing it stops the animation or drops the
//! timer. Made with no current scope, it lives as long as the runtime (a timer until it fires).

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

/// The longest spring substep.
const SUBSTEP_NS: i64 = 4_000_000;
/// The most one frame advances an animation, whatever the time since the previous frame.
const MAX_STEP_NS: i64 = 64_000_000;
/// A spring this close to its target, and this slow (units per second), has settled.
const SETTLE_DISTANCE: f64 = 0.01;
const SETTLE_SPEED: f64 = 0.01;
/// A timer due within this long keeps frames coming (one 60 Hz frame), except one set by
/// [`after_without_lead`]; a later one is the host's to schedule from
/// [`App::next_deadline_ns`](crate::App::next_deadline_ns).
const TIMER_LEAD_NS: i64 = 16_666_667;

/// A time step beyond this (or backwards) is a broken clock, not elapsed time.
const TIME_JUMP_NS: i64 = 10_000_000_000;
/// The longest idle gap an event's time may jump ahead by and still anchor timers: a day.
const MAX_IDLE_NS: i64 = 86_400_000_000_000;

/// Stiffness and damping ratios are clamped to these, so every spring is stable and settles in
/// bounded time: ω = √k ≥ 5 rad/s and 0.05 ≤ ζ ≤ 10 keep the slowest decay rate (ζω when
/// underdamped, ω/(ζ + √(ζ² − 1)) when overdamped) at 0.25/s or more, so a spring 100 away
/// settles within about 45 s, and the presets within about a second.
const STIFFNESS_RANGE: (f32, f32) = (25.0, 1.0e6);
const DAMPING_RATIO_RANGE: (f32, f32) = (0.05, 10.0);
/// Damping ratios this close to 1 use the critically damped solution (the over- and
/// underdamped ones divide by a value that goes to 0 there).
const CRITICAL_BAND: f64 = 1e-4;

/// A spring with unit mass: `x'' = −stiffness·(x − target) − c·x'`, where
/// `c = 2·damping_ratio·√stiffness`. A ratio of 1 is critically damped (the fastest approach
/// that never overshoots); below 1 it bounces.
///
/// A stiffness that is not finite or not positive becomes [`SpringConfig::SNAPPY`]'s, a ratio
/// that is not finite or negative becomes 1; then the stiffness is clamped to 25..=1e6 (so
/// ω = √k is at least 5 rad/s) and the ratio to 0.05..=10. That bounds the time to settle.
///
/// Build one with [`SpringConfig::new`] or take a preset ([`SpringConfig::SNAPPY`],
/// [`SpringConfig::GENTLE`], [`SpringConfig::BOUNCY`]); more fields may come.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SpringConfig {
    /// The spring constant `k` (unit mass): higher is faster.
    pub stiffness: f32,
    /// 1 is critically damped; below 1 it bounces.
    pub damping_ratio: f32,
}

impl SpringConfig {
    /// Fast, no overshoot: presses, toggles, scroll edges.
    pub const SNAPPY: SpringConfig = SpringConfig {
        stiffness: 700.0,
        damping_ratio: 1.0,
    };
    /// Slower, a hint of overshoot: larger movements.
    pub const GENTLE: SpringConfig = SpringConfig {
        stiffness: 300.0,
        damping_ratio: 0.85,
    };
    /// A visible bounce.
    pub const BOUNCY: SpringConfig = SpringConfig {
        stiffness: 400.0,
        damping_ratio: 0.6,
    };

    /// A spring of `stiffness` (the spring constant, unit mass) and `damping_ratio` (1 is
    /// critically damped). The values are kept as given; when the spring runs, they are
    /// sanitised and clamped as [`SpringConfig`] describes.
    #[must_use]
    pub const fn new(stiffness: f32, damping_ratio: f32) -> SpringConfig {
        SpringConfig {
            stiffness,
            damping_ratio,
        }
    }

    /// The natural frequency ω = √k (rad/s) and the damping ratio ζ, sanitised.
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

    /// Moves a spring of this config `dt_ms` on, exactly (the closed-form solution [`spring`]
    /// uses), from `displacement` (from its target) and `velocity` (units per second). Returns
    /// the new displacement and velocity. For widgets that drive their own motion in a
    /// [`ticker`]: a scroll view hands a fling's velocity to a spring at its edge. Inputs that
    /// are not finite count as 0, a negative `dt_ms` as 0, and the results are clamped to
    /// ±`f32::MAX`.
    pub fn step(self, displacement: f32, velocity: f32, dt_ms: f32) -> (f32, f32) {
        let finite = |v: f32| if v.is_finite() { f64::from(v) } else { 0.0 };
        let (omega, zeta) = self.physics();
        let t = finite(dt_ms).max(0.0) / 1e3;
        let (x, v) = spring_step(finite(displacement), finite(velocity), omega, zeta, t);
        (finite_f32(x), finite_f32(v))
    }

    /// The natural frequency ω = √stiffness in rad/s, after the clamping [`SpringConfig`]
    /// describes: what the spring actually uses (a critically damped spring leaving its target
    /// at v₀ peaks v₀ / (ω·e) away from it).
    pub fn angular_frequency(self) -> f32 {
        self.physics().0 as f32
    }

    /// Whether the spring, `displacement` from its target and moving at `velocity`, has settled, by
    /// the rule [`spring`] stops by: within 0.01 of it, slower than 0.01 per second. The rule is
    /// the same for every spring.
    pub fn is_settled(self, displacement: f32, velocity: f32) -> bool {
        f64::from(displacement).abs() < SETTLE_DISTANCE && f64::from(velocity).abs() < SETTLE_SPEED
    }
}

/// A tween's curve: progress in 0..=1 to eased progress. More curves may come.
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
    /// Material's standard accelerate curve, cubic-bezier(0.3, 0, 1, 1): slow, then speeding up.
    StandardAccelerate,
    /// Compose's default curve for a `tween` (`FastOutSlowInEasing`), cubic-bezier(0.4, 0, 0.2,
    /// 1): slow at the start, fast in the middle, slow at the end.
    FastOutSlowIn,
}

impl Easing {
    /// The eased progress at `t`. `t` is clamped to 0..=1, and NaN is 0, so the ends are exact.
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

/// A timed animation: over `duration_ms`, along `easing`. A duration of 0 jumps straight to
/// the target. Build one with [`Tween::new`]; more fields may come.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Tween {
    /// How long the animation runs, in ms.
    pub duration_ms: u32,
    /// The curve progress follows.
    pub easing: Easing,
}

impl Tween {
    /// A tween that runs `duration_ms` ms along `easing`.
    #[must_use]
    pub const fn new(duration_ms: u32, easing: Easing) -> Tween {
        Tween {
            duration_ms,
            easing,
        }
    }
}

/// An animated value: read it like a signal (it is one), and it follows its target over the
/// frames. `Copy`; it dies with the scope that made it. Like every handle, it panics when used
/// inside another runtime than the one that made it.
///
/// The hand-off methods move it directly, for gestures: [`Animated::set_position`] and
/// [`Animated::set_velocity`] (a fling's velocity handed to an overscroll spring), and
/// [`Animated::snap_to_target`]. On a dead animation they do nothing.
#[derive(Clone, Copy, Debug)]
pub struct Animated {
    key: Key,
    value: Signal<f32>,
}

impl Animated {
    /// The current value; subscribes the running effect or memo.
    ///
    /// # Panics
    ///
    /// When the animation's scope was disposed, or outside
    /// [`Runtime::enter`](crate::Runtime::enter).
    pub fn get(&self) -> f32 {
        self.value.get()
    }

    /// The current value without subscribing anyone.
    ///
    /// # Panics
    ///
    /// As [`Animated::get`].
    pub fn get_untracked(&self) -> f32 {
        self.value.get_untracked()
    }

    /// Whether the animation still exists (its scope has not been disposed).
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter), or inside another runtime than the
    /// one that made it.
    pub fn is_alive(&self) -> bool {
        self.value.is_alive() && clock().state.borrow().anims.get(self.key).is_some()
    }

    /// Whether it is moving (it then asks for frames), untracked. False once dead.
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

    /// Units per second, untracked: a spring's velocity, a running tween's slope, 0 at rest or
    /// once dead.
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

    /// Jumps to `x` now (readers see it at once), keeping a spring's velocity, and animates to
    /// the target from there; a tween starts its full duration again from `x`. Not finite:
    /// ignored.
    pub fn set_position(&self, x: f32) {
        if !x.is_finite() {
            return;
        }
        let write = clock().with_anim(self.key, |a| a.set_position(f64::from(x)));
        self.write(write.flatten());
    }

    /// Sets a spring's velocity (units per second), so it moves on from where it is. Ignored
    /// by tweens, and when not finite.
    pub fn set_velocity(&self, v: f32) {
        if !v.is_finite() {
            return;
        }
        clock().with_anim(self.key, |a| a.set_velocity(f64::from(v)));
    }

    /// Ends the motion at the target now.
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

/// A spring that follows `target()`: it starts at the first target, and when a signal the
/// target reads changes, it moves to the new target, keeping its velocity (a retarget mid-
/// flight does not stop it first). A target that is not finite is ignored.
///
/// It integrates the damped spring's exact solution (closed form, per substep), so it is
/// stable at any stiffness, and a critically damped spring released from rest never
/// overshoots. It has settled when it is within 0.01 of the target and slower than 0.01 per
/// second; it then snaps to the target and stops asking for frames.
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

/// A tween that follows `target()`: it starts at the first target, and when the target
/// changes it runs from where it is to the new target over the duration, along the easing.
/// A target that is not finite is ignored.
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
        // `on_cleanup` would never run: register nothing (the signal is already dead).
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
    // The effect is the only reader of `target`, so the animation follows exactly what it reads.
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

/// The current frame time in ns on the host's monotonic clock: the latest time given to
/// [`App::frame`](crate::App::frame), written once per frame before effects run (0 before the
/// first frame). Reading it tracked re-runs the reader every frame that is drawn, but asks for
/// no frames by itself.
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
    // A root scope nobody disposes: the signal lives as long as the runtime.
    let s = create_root_scope().run(|| signal(now));
    clock.state.borrow_mut().frame_time = Some(s);
    s
}

/// Calls `f` once, at the first frame at least `delay_ms` after now, and returns a handle to
/// cancel it. "Now" is the time of what is being handled: the frame's time inside
/// [`App::frame`](crate::App::frame), the event's time inside
/// [`App::pointer`](crate::App::pointer). Anywhere else (in
/// [`App::update`](crate::App::update), say) the app does not know the time, so the timer
/// waits for the next frame and counts from that frame's time: it fires at most a frame late,
/// never early, and asks for that frame (`next_deadline_ns` reports it as due).
///
/// Timers fire only inside `App::frame`, before the layout (not in `update` or `pointer`); a
/// timer due within a frame keeps frames coming, and the host schedules a frame for a later one
/// from [`App::next_deadline_ns`](crate::App::next_deadline_ns). A host that draws no frame does
/// not run them: the Android host draws none while the app is in the background (unless the app
/// keeps its text there) or has no surface, so a timer does not fire until the first frame
/// after the return. Work that must go on in the background steps from a thread of its own and
/// sends through a [`UiSender`](crate::UiSender), whose values are delivered without a frame.
///
/// The timer belongs to the current scope: disposing it first drops `f` unrun. Set by a handler
/// or a [`ticker`] call, it belongs to the scope the handler or ticker was made in instead of
/// that one call's scope, so the next call does not cancel it. What that call created goes at
/// the next call, so the timer may outlive it: reach such handles with [`Signal::try_set`] and
/// [`Signal::try_get`], which do nothing on a dead one, instead of `set` and `get`, which
/// panic.
///
/// `f` runs as a handler call does: in a fresh scope below the one the timer belongs to. What
/// it creates (a signal, an effect, a ticker) lives until the next timer of that scope fires,
/// or until that scope goes, so a timer set again and again (a blink, a timer per tap) does not
/// pile up what each run makes. A timer `f` sets belongs to the timer's own scope, as one set
/// by a handler does, so a timer that sets itself again keeps going. Keep what must last
/// longer in a scope of its own.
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

/// [`after`] with no frame lead: as a [sleeping](Ticker::sleep) ticker, the timer asks for no
/// frame until it is due, and the host wakes for it from
/// [`App::next_deadline_ns`](crate::App::next_deadline_ns). For a timer whose only effect is
/// a change at its deadline (the delayed press), where a frame before it would draw nothing
/// new.
pub(crate) fn after_without_lead(delay_ms: u32, f: impl FnOnce() + 'static) -> Timer {
    after_with_lead(delay_ms, false, f)
}

fn after_with_lead(delay_ms: u32, lead: bool, f: impl FnOnce() + 'static) -> Timer {
    if owner_disposed() {
        return Timer::new(Key::DEAD);
    }
    // Not a handler call's scope: that goes at the next call, and the timer must outlive it.
    let owner = lasting_owner();
    // Its own scope, disposed when it fires, so a long-lived owner does not collect one cleanup
    // per timer it ever set.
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

/// A handle to an [`after`] timer: `Copy`, and dropping it does not cancel the timer. It panics
/// when used inside another runtime than the one that made it.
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

    /// Drops the callback unrun. Does nothing once it fired or was cancelled.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn cancel(self) {
        let removed = clock().state.borrow_mut().timers.remove(self.key);
        if let Some(timer) = removed {
            // Frees its scope (whose cleanup finds nothing left), then drops `f` with no
            // borrow held.
            timer.scope.dispose();
        }
    }

    /// Whether it has neither fired nor been cancelled (nor lost its scope).
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn is_pending(self) -> bool {
        clock().state.borrow().timers.get(self.key).is_some()
    }
}

/// A per-frame callback for motion that is not a spring or a tween (a fling's decay): once
/// [started](Ticker::start), `f(dt_ms)` is called in every frame, with the milliseconds since
/// the previous call, and keeps frames coming until it returns false or the ticker is
/// [stopped](Ticker::stop). It starts stopped. Motion that changes in steps lets the ticker
/// [sleep](Ticker::sleep) between them, so it asks for frames only at its step rate.
///
/// The first call after a start gets the time since the start: since the event's time when
/// started in a [`App::pointer`](crate::App::pointer) handler (a fling released by an `Up`
/// counts from the `Up`), since the frame's time inside a frame, and 0 elsewhere. `dt_ms` is
/// never negative and at most 64 (a stalled frame does not throw the motion far). Tickers run
/// in [`App::frame`](crate::App::frame) after the animations step and before effects; one
/// started there is first called in the next frame. A ticker, asleep or not, runs only in a
/// frame: while a host draws none (the Android host in the background, unless the app keeps
/// its text there, or with no surface) it does not run, and its next call comes with the first
/// frame after. For steps that must go on then, send from a thread through a
/// [`UiSender`](crate::UiSender): its values are delivered without a frame.
///
/// Each call of `f` runs in a fresh scope below the scope that made the ticker, disposed before
/// the next call, so what a call creates does not pile up (an [`after`] timer it sets belongs
/// to the ticker's scope instead). `f` is dropped when that scope is disposed. A call that
/// panics stops the ticker; the panic propagates from `App::frame` after the other tickers ran.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn ticker(f: impl FnMut(f32) -> bool + 'static) -> Ticker {
    if owner_disposed() {
        return Ticker::new(Key::DEAD);
    }
    let mut f = f;
    let mut calls = CallScopes::new();
    // Owned by a disposed scope: false, which stops it.
    let f: Rc<RefCell<dyn FnMut(f32) -> bool>> = Rc::new(RefCell::new(move |dt: f32| {
        calls.run(|| f(dt)).unwrap_or(false)
    }));
    add_ticker(f)
}

/// Makes the ticker's slot, freed with the current scope. Apart from [`ticker`], which is compiled
/// for every closure, so that an app holds it once.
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

/// A handle to a [`ticker`]: `Copy`; it dies with the scope that made it. It panics when used
/// inside another runtime than the one that made it.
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

    /// Starts calling it every frame (see [`ticker`] for the first `dt_ms`). Does nothing
    /// while it runs (asleep too: see [`Ticker::sleep`]), or once it is dead.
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

    /// Stops the calls (and the frames they asked for), and drops a [sleep](Ticker::sleep).
    /// Does nothing once stopped or dead.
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

    /// Skips its calls until the first frame at least `delay_ms` after now, for motion that
    /// changes in steps (a spinner whose dot moves 8 times a second): call it from the
    /// ticker's own callback with the time to its next step, and return true. "Now" is as for
    /// [`after`]: the time of what is being handled (the frame's, inside a ticker call or a
    /// paint); anywhere else the app does not know the time, so the sleep counts from the next
    /// frame, which it asks for. While it sleeps the ticker still [runs](Ticker::is_running)
    /// but asks for no frame: [`App::next_deadline_ns`](crate::App::next_deadline_ns) reports
    /// its wake time for the host to schedule a frame then, and no frame comes before unless
    /// something else asks. Its next call's `dt_ms` is the time since its last call, capped at
    /// 64 ms as always: read [`frame_time`] for the time itself.
    ///
    /// A later call replaces the wake time; [`Ticker::start`] (while it runs) leaves it, and
    /// [`Ticker::stop`] drops it. After a delay of 0 the next frame calls it. Does nothing
    /// while it is stopped, or once it is dead. Touches no heap.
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
                // As `after`: counted from the next frame, when it starts.
                None => {
                    t.wake_ns = None;
                    t.sleep_from_next_ns = Some(delay_ns);
                }
            }
        }
    }

    /// [`Ticker::sleep`] with an absolute wake time: skips its calls until the first frame at
    /// or after `wake_ns`, on the clock of [`frame_time`] (the times passed to
    /// [`App::frame`](crate::App::frame)). For motion that steps on a fixed grid: the next
    /// step's time is exact, which a delay in whole ms cannot be. A time already past
    /// wakes it at the next frame. Unlike `sleep`, a call outside a frame does not wait for a
    /// frame to count from.
    ///
    /// A later call (or `sleep`) replaces the wake time; [`Ticker::start`] (while it runs)
    /// leaves it, [`Ticker::stop`] drops it, and a clock reset moves it back with the clock, as
    /// it does a `sleep`. Does nothing while it is stopped, or once it is dead. Touches no heap.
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

    /// Whether it is started (and alive).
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

/// A [`ticker`]'s state in the clock.
struct TickerSlot {
    /// Runs the user's function in its call scope (see [`ticker`]).
    f: Rc<RefCell<dyn FnMut(f32) -> bool>>,
    running: bool,
    /// The time it was last called (or started at); `None`: its next call gets 0.
    last_ns: Option<i64>,
    /// While it runs: no call before this time (see [`Ticker::sleep`]).
    wake_ns: Option<i64>,
    /// A sleep set outside a frame or event: this long from the next frame's start, when it
    /// becomes `wake_ns` (as an [`after`] timer waits for a frame to count from).
    sleep_from_next_ns: Option<i64>,
}

/// One ticker call due in a frame, taken out of the clock so it runs with no borrow held.
pub(crate) struct TickerCall {
    key: Key,
    f: Rc<RefCell<dyn FnMut(f32) -> bool>>,
    dt_ms: f32,
}

impl TickerCall {
    /// Calls it; returns whether it wants to go on. Owned by a disposed scope: false.
    pub(crate) fn call(&self) -> bool {
        let Ok(mut f) = self.f.try_borrow_mut() else {
            // Already running (a ticker cannot call itself): skip this frame.
            return true;
        };
        f(self.dt_ms)
    }
}

/// The current runtime's clock.
pub(crate) fn clock() -> Rc<Clock> {
    extension::<Clock>()
}

/// The animations and timers of one runtime, stepped by the app's frames. Borrowed only
/// briefly: no user code runs (and no signal is written) while it is borrowed.
pub(crate) struct Clock {
    state: RefCell<ClockState>,
}

impl Default for Clock {
    /// The current runtime's clock: its handles carry that runtime's id.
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
    /// The last frame's time.
    frame_ns: i64,
    /// The time of the last frame or event seen.
    latest_ns: i64,
    /// The time timers set now count from: the frame's or event's being handled, if any.
    dispatch_ns: Option<i64>,
    /// The frame time animations were last stepped to; `None` while none runs.
    last_step_ns: Option<i64>,
    anims: Slots<Anim>,
    timers: Slots<PendingTimer>,
    tickers: Slots<TickerSlot>,
    next_timer_seq: u64,
    frame_time: Option<Signal<i64>>,
    /// The scopes timer callbacks run in, one set per scope the timers belong to (`None`: no
    /// scope): each callback's scope goes when the next timer of the same owner fires (see
    /// [`PendingTimer::fire`]). Entries of owners that went are dropped once they are as many as
    /// those kept, so this follows the owners alive.
    fired: HashMap<Option<Scope>, CallScopes>,
    /// The size at which `fired` is pruned next.
    prune_fired_at: usize,
}

/// The fewest `ClockState::fired` entries worth pruning.
const PRUNE_FIRED_MIN: usize = 16;

impl Clock {
    /// Starts a frame at `now_ns`: the new frame time, whichever way it moved. A step back or
    /// of more than 10 s makes this frame step animations by 0. Timers set since the last frame
    /// or event start counting now.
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

    /// Notes an event's time.
    pub(crate) fn note_event_time(&self, time_ns: i64) {
        self.state.borrow_mut().observe(time_ns);
    }

    /// Whether timers may count from an event at `time_ns`: any time from 10 s before the
    /// latest known time to a day after it (an idle app sees no frames, so a real event can be
    /// far ahead of the last one). Further back is a clock reset; further ahead, or within a
    /// day of `i64::MAX` (where deadlines saturate), a broken clock.
    pub(crate) fn trusts_event_time(&self, time_ns: i64) -> bool {
        let ahead = time_ns.saturating_sub(self.state.borrow().latest_ns);
        (-TIME_JUMP_NS..=MAX_IDLE_NS).contains(&ahead) && time_ns <= i64::MAX - MAX_IDLE_NS
    }

    /// Makes timers set until the guard drops count from `time_ns`.
    pub(crate) fn dispatch_at(self: &Rc<Self>, time_ns: i64) -> DispatchGuard {
        let previous = self.state.borrow_mut().dispatch_ns.replace(time_ns);
        DispatchGuard {
            clock: Rc::clone(self),
            previous,
        }
    }

    /// The time of what is being handled: the event's inside a trusted
    /// [`App::pointer`](crate::App::pointer), the frame's inside `App::frame`; `None` elsewhere.
    pub(crate) fn dispatch_ns(&self) -> Option<i64> {
        self.state.borrow().dispatch_ns
    }

    /// The last frame's time.
    pub(crate) fn frame_ns(&self) -> i64 {
        self.state.borrow().frame_ns
    }

    /// The owners whose timer callbacks' scopes are kept (see `ClockState::fired`).
    #[cfg(test)]
    pub(crate) fn timer_owners(&self) -> usize {
        self.state.borrow().fired.len()
    }

    pub(crate) fn frame_time_signal(&self) -> Option<Signal<i64>> {
        self.state.borrow().frame_time
    }

    /// Whether an animation runs, a ticker runs awake or a sleeping one is due (its wake time
    /// gets no lead: a frame before it draws nothing, and the host asks for the deadline again),
    /// or a timer is due within a frame (or waits for one to count from). A timer set by
    /// [`after_without_lead`] gets no lead either, as a sleeping ticker.
    pub(crate) fn wants_frame(&self) -> bool {
        let s = self.state.borrow();
        let soon = s.latest_ns.saturating_add(TIMER_LEAD_NS);
        let timer_due = |t: &PendingTimer| {
            let due_by = if t.lead { soon } else { s.latest_ns };
            t.deadline.unwrap_or(s.latest_ns) <= due_by
        };
        s.anims.iter().any(|a| a.active)
            // A sleeping ticker only once it is due: its wake time is the host's to schedule
            // (unlike a timer's, no lead: a step a frame late is no matter, a frame early is
            // a wasted one).
            || s.tickers
                .iter()
                .any(|t| t.running && t.wake_ns.is_none_or(|w| w <= s.latest_ns))
            || s.timers.iter().any(timer_due)
    }

    /// Puts the running tickers' calls for a frame at `now` in `calls` (emptied first), each
    /// with its time since its last call (which becomes `now`). The caller keeps `calls` from
    /// frame to frame, so a steady frame's calls touch no heap.
    pub(crate) fn ticker_calls(&self, now: i64, calls: &mut Vec<TickerCall>) {
        let mut s = self.state.borrow_mut();
        calls.clear();
        let runtime = s.tickers.runtime;
        for (i, slot) in s.tickers.slots.iter_mut().enumerate() {
            let Some(t) = slot.value.as_mut().filter(|t| t.running) else {
                continue;
            };
            // Asleep until later (see `Ticker::sleep`); due now, it wakes for this call.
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

    /// Stops the ticker of `call` (it returned false or panicked).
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

    /// The earliest wake time of a running ticker that is asleep.
    pub(crate) fn next_ticker_wake_ns(&self) -> Option<i64> {
        self.state.borrow().next_ticker_wake()
    }

    /// Timers set from now on fire at a later frame than the ones before this mark.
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

    /// Steps the running animations to `now`; returns the values to write into their signals.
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

    /// Runs `f` on the animation `key`, if it exists. `f` must not call user code.
    ///
    /// An animation that `f` sets moving while none was being stepped counts from the time of
    /// what is being handled (an event, a frame), as [`Ticker::start`] does, so its first frame
    /// moves. With nothing being handled it counts from its first frame (which steps by 0). A
    /// base already set by a running animation is kept: moving it would cut that one's step.
    fn with_anim<R>(&self, key: Key, f: impl FnOnce(&mut Anim) -> R) -> Option<R> {
        let mut state = self.state.borrow_mut();
        let s = &mut *state;
        let anim = s.anims.get_mut(key)?;
        let was_active = anim.active;
        let r = f(anim);
        if !was_active && anim.active {
            // With no other one moving, a base is left over from motion that was ended between
            // frames (a snap, a disposed scope) and is as old as that motion.
            let alone = s.anims.iter().filter(|a| a.active).nth(1).is_none();
            if alone || s.last_step_ns.is_none() {
                s.last_step_ns = s.dispatch_ns;
            }
        }
        Some(r)
    }
}

impl ClockState {
    /// The earliest deadline: of the timers (one still waiting for a frame to count from is
    /// due now) and of the running tickers asleep (see [`Ticker::sleep`]).
    fn next_deadline(&self) -> Option<i64> {
        self.timer_deadline()
            .into_iter()
            .chain(self.ticker_wakes())
            .min()
    }

    /// The wake time of the earliest running ticker that is asleep (see [`Ticker::sleep`]).
    fn next_ticker_wake(&self) -> Option<i64> {
        self.ticker_wakes().min()
    }

    /// The wake times of the running tickers that are asleep.
    fn ticker_wakes(&self) -> impl Iterator<Item = i64> + '_ {
        self.tickers
            .iter()
            .filter(|t| t.running)
            // A sleep waiting for a frame to count from is due now, as such a timer is.
            .filter_map(|t| t.wake_ns.or(t.sleep_from_next_ns.map(|_| self.latest_ns)))
    }

    /// The earliest timer deadline; a timer still waiting for a frame to count from is due
    /// now.
    fn timer_deadline(&self) -> Option<i64> {
        self.timers
            .iter()
            .map(|t| t.deadline.unwrap_or(self.latest_ns))
            .min()
    }

    /// Takes `t` as the latest time. More than 10 s back is a clock reset: pending timers move
    /// back with it, keeping their remaining delay.
    fn observe(&mut self, t: i64) {
        let back = self.latest_ns.saturating_sub(t);
        if back > TIME_JUMP_NS {
            for timer in self.timers.iter_mut() {
                if let Some(d) = &mut timer.deadline {
                    *d = d.saturating_sub(back);
                }
            }
            // A sleeping ticker keeps its remaining sleep too.
            for ticker in self.tickers.iter_mut() {
                if let Some(w) = &mut ticker.wake_ns {
                    *w = w.saturating_sub(back);
                }
            }
        }
        self.latest_ns = t;
    }
}

/// Restores the previous dispatch time on drop (on unwind too).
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

/// `x` as an `f32`, clamped to ±`f32::MAX` so a huge value does not become infinite.
fn finite_f32(x: f64) -> f32 {
    x.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
}

/// A pending [`after`] timer.
pub(crate) struct PendingTimer {
    /// `None` until a frame gives it a time to count from.
    deadline: Option<i64>,
    delay_ns: i64,
    /// Due within [`TIMER_LEAD_NS`], it asks for frames; without a lead, only once due.
    lead: bool,
    seq: u64,
    f: Box<dyn FnOnce()>,
    owner: Option<Scope>,
    scope: Scope,
}

impl PendingTimer {
    /// Calls the callback in a fresh call scope below the scope that owns the timer, after the
    /// one its previous timer ran in goes (see [`after`]).
    pub(crate) fn fire(self) {
        let PendingTimer {
            f, owner, scope, ..
        } = self;
        // Its cleanup finds the timer already taken out.
        scope.dispose();
        if owner.is_some_and(|o| !o.is_alive()) {
            // Unreachable: the timer's scope died with its owner and took the timer out.
            return;
        }
        let clock = clock();
        let kept = clock.state.borrow_mut().fired.remove(&owner);
        let mut calls = kept.unwrap_or_else(|| match owner {
            Some(o) => o.run(CallScopes::new),
            // Called with no current scope (in `App::frame`): each call gets a root scope.
            None => CallScopes::new(),
        });
        // Disposes the previous callback's scope first, which may dispose the owner too. A
        // panic is caught so `calls` goes back as after any call: dropped in the unwind, it
        // would dispose this call's scope (and run its cleanups) there and then.
        let ran = catch_unwind(AssertUnwindSafe(|| calls.run(f)));
        if owner.is_none_or(Scope::is_alive) {
            let dead = {
                let mut s = clock.state.borrow_mut();
                s.fired.insert(owner, calls);
                s.prune_fired()
            };
            // Their scopes went with their owners: nothing runs as they drop.
            drop(dead);
        }
        if let Err(panic) = ran {
            resume_unwind(panic);
        }
    }
}

impl ClockState {
    /// Takes out the [`ClockState::fired`] entries of owners that went, once there are as many
    /// entries as there were after the last prune.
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
    /// Moving: stepped each frame, and wants frames.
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

    /// A new target. The first one is where it starts: returns the value to show.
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
                    // No duration: it stays at the target.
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

    /// The value to write when it differs from the one shown.
    fn show(&mut self) -> Option<f32> {
        let p = finite_f32(self.position());
        (p != self.shown).then(|| {
            self.shown = p;
            p
        })
    }

    /// Advances by `dt_ns` (0 included: a spring already at rest settles).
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

/// The exact solution of `x'' = −ω²x − 2ζωx'` after `t` seconds from displacement `x0` and
/// velocity `v0`: the new displacement and velocity.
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

/// A generational slot key. A removed slot's generation moves on, so old keys are dead.
/// `runtime` names the runtime whose clock issued it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    index: u32,
    generation: u32,
    runtime: u32,
}

impl Key {
    /// Never issued: generations start at 1. It is dead in every runtime.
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

/// A small generational arena, of one runtime's clock (and of its host-fling handles,
/// `crate::fling`).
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

    /// Panics for a key another runtime's clock issued: a handle used in the wrong runtime
    /// would otherwise name one of this runtime's animations or timers.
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
