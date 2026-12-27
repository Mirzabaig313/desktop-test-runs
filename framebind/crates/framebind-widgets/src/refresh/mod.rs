//! Pull to refresh: what a scroll view or a list is given to refresh its content ([`refresh`]),
//! and the pull itself ([`Pull`]): how far down the indicator hangs, when a release asks for a
//! refresh, and the spring that brings the indicator to rest. The form is Material 3's
//! `PullToRefreshBox`: the content stays still at the top and the indicator comes down over it.
//!
//! The scroll view holds the content still and tells the pull how far the finger went
//! (`scroll/physics.rs`: `Scroll::pull`); everything else is here, so any scroller built on the
//! scroll view gets it by handing its [`Refresh`] on.

mod indicator;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::{
    BuildCx, ElementId, Memo, Signal, SpringConfig, Ticker, effect, memo, signal, ticker, untrack,
};

use crate::settle::{RestFrame, spring_toward, valid_scale};
use crate::text_value::TextValue;

/// How far down the indicator hangs, in dp, when a release refreshes, and where it rests while
/// the refresh runs. Material 3's `PullToRefreshDefaults.PositionalThreshold`.
pub(crate) const REFRESH_TRIGGER_DP: f32 = 80.0;
/// The furthest down the indicator hangs, in dp, however far the finger goes: Material 3's
/// overshoot past the threshold ends at the threshold's own length.
pub(crate) const MAX_PULL_DP: f32 = 160.0;
/// How much of the finger's move the indicator follows: Material 3's `DragMultiplier`.
const PULL_SHARE: f32 = 0.5;
/// The spring that brings the indicator to its resting place or away: Compose's default
/// `spring()`, which Material 3's state animates with (critically damped, stiffness 1,500).
const RETURN: SpringConfig = SpringConfig::new(1_500.0, 1.0);

/// How a scroll view or a list refreshes its content: see [`refresh`].
#[must_use]
pub struct Refresh {
    on_refresh: Box<dyn FnMut()>,
    refreshing: Box<dyn Fn() -> bool>,
    label: Rc<dyn Fn() -> String>,
}

/// Pull to refresh, for [`ScrollView::refresh`](crate::ScrollView::refresh),
/// [`VirtualList::refresh`](crate::VirtualList::refresh) and
/// [`VirtualGrid::refresh`](crate::VirtualGrid::refresh): a drag down at the top of the content
/// brings an indicator down over it, and a release far enough calls `on_refresh`.
///
/// ```
/// use framebind_core::{Signal, signal};
/// use framebind_widgets::{refresh, text, virtual_list};
///
/// # fn inbox() -> framebind_widgets::VirtualList {
/// let loading: Signal<bool> = signal(false);
/// virtual_list(|| 100, 72.0, |i| text(format!("Mail {i}"))).refresh(
///     // Start the work here, and set `loading` back to false when it is done.
///     refresh(move || loading.set(true)).refreshing(move || loading.get()),
/// )
/// # }
/// ```
///
/// - The app says whether a refresh runs, with [`Refresh::refreshing`]: the indicator turns while
///   it does, whether a pull or the app started it, and goes when it ends. Without it the
///   indicator goes as soon as the finger lifts.
/// - The content stays still while it is pulled. The indicator follows half of the finger's move,
///   and less past 80 dp, where a release refreshes: 160 dp of the finger. A drag back up takes
///   the pull back first, then scrolls. A trackpad scroll pulls as a finger does.
/// - `on_refresh` is called once for a release, and not while a refresh runs. A fling that
///   reaches the top bounces, a mouse wheel's steps stop there, and a drag that another
///   gesture takes away springs back: none of them refreshes. What `on_refresh` creates (a
///   signal, a timer) lives until its next call, or until the view goes.
/// - To accessibility services the view has an action named by [`Refresh::label`] that calls
///   `on_refresh`; it is not there while a refresh runs. A pull made then does nothing. No key refreshes: where a keyboard is
///   expected, give the screen a refresh button too.
/// - The indicator is a circle in the look's sheet material and raised level, just under the
///   [content inset](crate::ScrollView::content_inset) at the top. With
///   [`Env::reduce_motion`](framebind_core::Env::reduce_motion) it comes and goes at once. It
///   takes no touch, and nothing of it is built while it does not show.
pub fn refresh(on_refresh: impl FnMut() + 'static) -> Refresh {
    Refresh {
        on_refresh: Box::new(on_refresh),
        refreshing: Box::new(|| false),
        label: TextValue::from("Refresh").into_reader(),
    }
}

impl Refresh {
    /// Whether a refresh runs, following what `f` reads. The indicator shows while it is true,
    /// also for a refresh no pull started.
    pub fn refreshing(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.refreshing = Box::new(f);
        self
    }

    /// What accessibility services call the action and the indicator that turns, following what
    /// `label` reads; "Refresh" by default. While it reads empty there is no action.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = label.into().into_reader();
        self
    }
}

/// How far down the indicator hangs, in dp, for a finger `pulled` dp past the top: half the way
/// up to [`REFRESH_TRIGGER_DP`], then less and less, up to [`MAX_PULL_DP`].
fn place_of(pulled: f32) -> f32 {
    let followed = pulled.max(0.0) * PULL_SHARE;
    if followed <= REFRESH_TRIGGER_DP {
        return followed;
    }
    let past = (followed / REFRESH_TRIGGER_DP - 1.0).min(2.0);
    REFRESH_TRIGGER_DP + (MAX_PULL_DP - REFRESH_TRIGGER_DP) * (past - past * past / 4.0)
}

/// The pull of one scroll view: what its drags and the app's refresh do to the indicator.
pub(crate) struct Pull {
    /// Whether the app says a refresh runs.
    refreshing: Memo<bool>,
    label: Rc<dyn Fn() -> String>,
    /// Asks for a refresh: each write runs the app's `on_refresh` in the flush, in a scope of its
    /// own, not in the scope of the drag's handler, which the next touch disposes of.
    asked: Signal<u32>,
    /// How far the finger holds the content pulled, in dp of the finger's move.
    pulled: Cell<f32>,
    /// The part of `pulled` the finger moved while a refresh ran, which does not count: Material 3
    /// ignores a pull then.
    ignored: Cell<f32>,
    /// How far down the indicator hangs, in dp from the top inset to its lower edge; 0 hidden.
    place: Signal<f32>,
    /// The indicator shows: `place` is above 0. A signal, not a memo of `place`, whose run on
    /// each frame of a pull would touch the heap.
    showing: Signal<bool>,
    /// The spring's speed in dp/s, and the frames its rest is judged by.
    speed: Cell<f32>,
    frame: RefCell<RestFrame>,
    scale: Signal<f32>,
    reduce_motion: Signal<bool>,
    /// Springs the indicator to [`Pull::target`]; while the spring runs, a pull moves the target.
    spring: Ticker,
}

impl Pull {
    /// The pull for `refresh`, in the scope the view is built in. A refresh that runs already
    /// shows at once.
    pub(crate) fn new(cx: &BuildCx, refresh: Refresh) -> Rc<Pull> {
        let Refresh {
            mut on_refresh,
            refreshing,
            label,
        } = refresh;
        let refreshing = memo(refreshing);
        let asked = signal(0_u32);
        effect(move || {
            if asked.get() > 0 {
                untrack(&mut on_refresh);
            }
        });
        let runs = untrack(|| refreshing.get());
        let place = signal(if runs { REFRESH_TRIGGER_DP } else { 0.0 });
        let env = cx.env();
        let pull = Rc::new_cyclic(|me: &std::rc::Weak<Pull>| {
            let me = me.clone();
            Pull {
                refreshing,
                label,
                asked,
                pulled: Cell::new(0.0),
                ignored: Cell::new(0.0),
                place,
                showing: signal(runs),
                speed: Cell::new(0.0),
                frame: RefCell::new(RestFrame::new()),
                scale: env.scale,
                reduce_motion: env.reduce_motion,
                spring: ticker(move |dt_ms| me.upgrade().is_some_and(|pull| pull.step(dt_ms))),
            }
        });
        let follows = Rc::clone(&pull);
        effect(move || {
            follows.refreshing.get();
            untrack(|| follows.go_to_target());
        });
        pull
    }

    /// The finger holds the content `pulled` dp past the top now; 0 once no drag does.
    pub(crate) fn follow(&self, pulled: f32) {
        let before = self.pulled.replace(pulled);
        if before.to_bits() == pulled.to_bits() {
            return;
        }
        if pulled <= 0.0 {
            self.ignored.set(0.0);
        } else if self.refreshing.get_untracked() {
            self.ignored.set(self.ignored.get() + pulled - before);
        }
        if pulled > 0.0 && !self.spring.is_running() {
            self.hang_at(self.target());
        } else {
            self.go_to_target();
        }
    }

    /// The finger lets go `pulled` dp past the top: far enough, and with no refresh running, it
    /// asks for one.
    pub(crate) fn let_go(&self, pulled: f32) {
        if place_of(pulled - self.ignored.get()) >= REFRESH_TRIGGER_DP {
            self.ask();
        }
    }

    /// Gives the view's element `viewport` the refresh action, for services with no gesture. It
    /// goes while a refresh runs: an action with no name is not in the tree.
    pub(crate) fn offer_action(self: &Rc<Self>, cx: &mut BuildCx, viewport: ElementId) {
        let (refreshing, label) = (self.refreshing, Rc::clone(&self.label));
        let name = move || {
            if refreshing.get() {
                String::new()
            } else {
                label()
            }
        };
        let pull = Rc::clone(self);
        cx.accessibility_action(viewport, name, move || pull.ask());
    }

    fn ask(&self) {
        if !self.refreshing.get_untracked() {
            self.asked
                .set(self.asked.get_untracked().wrapping_add(1).max(1));
        }
    }

    /// Where the indicator belongs now: its resting place while a refresh runs, whatever the
    /// finger does.
    fn target(&self) -> f32 {
        if self.refreshing.get_untracked() {
            return REFRESH_TRIGGER_DP;
        }
        place_of(self.pulled.get() - self.ignored.get())
    }

    /// Springs the indicator to its target; with reduced motion it is there at once.
    fn go_to_target(&self) {
        let target = self.target();
        if self.reduce_motion.get_untracked() {
            self.spring.stop();
            self.speed.set(0.0);
            self.hang_at(target);
        } else if self.place.get_untracked() != target {
            self.spring.start();
        }
    }

    /// One frame of the spring. Whether it still moves.
    fn step(&self, dt_ms: f32) -> bool {
        let (mut place, mut speed) = (self.place.get_untracked(), self.speed.get());
        let rest_ms = self.frame.borrow_mut().judge_by(dt_ms);
        let moves = spring_toward(
            RETURN,
            &mut place,
            &mut speed,
            self.target(),
            (dt_ms, rest_ms),
            valid_scale(self.scale.get_untracked()),
        );
        self.speed.set(speed);
        // A target that came nearer under a fast spring is not passed upwards out of the view.
        self.hang_at(place.max(0.0));
        moves
    }

    fn hang_at(&self, place: f32) {
        if self.place.get_untracked().to_bits() != place.to_bits() {
            self.place.set(place);
        }
        let shows = place > 0.0;
        if self.showing.get_untracked() != shows {
            self.showing.set(shows);
        }
    }
}

#[cfg(test)]
mod tests;
