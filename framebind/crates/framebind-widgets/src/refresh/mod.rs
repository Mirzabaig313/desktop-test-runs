//! Pull to refresh, in the form of Material 3's `PullToRefreshBox`: the content stays still and an
//! indicator comes down over it.
//!
//! The scroll view holds the content and reports how far the finger went (`Scroll::pull` in
//! `scroll/physics.rs`). Everything else is here.

mod indicator;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::{
    BuildCx, ElementId, Memo, Signal, SpringConfig, Ticker, effect, memo, signal, ticker, untrack,
};

use crate::settle::{RestFrame, spring_toward, valid_scale};
use crate::text_value::TextValue;

/// Where a release refreshes and where the indicator rests while the refresh runs, in dp. Material
/// 3's `PullToRefreshDefaults.PositionalThreshold`.
pub(crate) const REFRESH_TRIGGER_DP: f32 = 80.0;
/// The furthest down the indicator goes. As in Material 3.
pub(crate) const MAX_PULL_DP: f32 = 160.0;
/// The share of the finger's move that the indicator follows. Material 3's `DragMultiplier`.
const PULL_SHARE: f32 = 0.5;
/// Compose's default `spring()`, which Material 3 uses here.
const RETURN: SpringConfig = SpringConfig::new(1_500.0, 1.0);

/// How a view refreshes its content: see [`refresh`].
#[must_use]
pub struct Refresh {
    on_refresh: Box<dyn FnMut()>,
    refreshing: Box<dyn Fn() -> bool>,
    label: Rc<dyn Fn() -> String>,
}

/// Pull to refresh, for [`ScrollView::refresh`](crate::ScrollView::refresh),
/// [`VirtualList::refresh`](crate::VirtualList::refresh) and
/// [`VirtualGrid::refresh`](crate::VirtualGrid::refresh). A drag down at the top of the content
/// brings down an indicator, and a release after about 160 dp calls `on_refresh`.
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
/// - Say whether a refresh runs with [`Refresh::refreshing`]. The indicator then turns until it
///   ends, also for a refresh that no pull started. Without it the indicator goes when the finger
///   lifts.
/// - `on_refresh` is not called while a refresh runs. Flings and mouse wheels never call it. A
///   trackpad pulls as a finger does.
/// - What `on_refresh` creates, such as a signal or a timer, lives until its next call.
/// - Screen readers get an action with the name [`Refresh::label`]. There is no key for it, so add
///   a refresh button where a keyboard is expected.
pub fn refresh(on_refresh: impl FnMut() + 'static) -> Refresh {
    Refresh {
        on_refresh: Box::new(on_refresh),
        refreshing: Box::new(|| false),
        label: TextValue::from("Refresh").into_reader(),
    }
}

impl Refresh {
    /// Whether a refresh runs. The indicator shows while `f` reads true.
    pub fn refreshing(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.refreshing = Box::new(f);
        self
    }

    /// The name of the action and of the turning indicator for screen readers. "Refresh" by
    /// default. An empty name removes the action.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = label.into().into_reader();
        self
    }
}

/// Where the indicator hangs for a finger `pulled` dp past the top: half the way, and less and less
/// past [`REFRESH_TRIGGER_DP`].
fn place_of(pulled: f32) -> f32 {
    let followed = pulled.max(0.0) * PULL_SHARE;
    if followed <= REFRESH_TRIGGER_DP {
        return followed;
    }
    let past = (followed / REFRESH_TRIGGER_DP - 1.0).min(2.0);
    REFRESH_TRIGGER_DP + (MAX_PULL_DP - REFRESH_TRIGGER_DP) * (past - past * past / 4.0)
}

/// The pull of one scroll view.
pub(crate) struct Pull {
    refreshing: Memo<bool>,
    label: Rc<dyn Fn() -> String>,
    /// Each write runs the app's `on_refresh` in the flush, in a scope of its own. The scope of the
    /// drag's handler would go with the next touch.
    asked: Signal<u32>,
    /// How far the finger pulls the content, in dp of its own move.
    pulled: Cell<f32>,
    /// The part of `pulled` that came while a refresh ran. It does not count, as in Material 3.
    ignored: Cell<f32>,
    /// How far below the top inset the indicator's lower edge hangs, in dp. 0 is hidden.
    place: Signal<f32>,
    /// Whether `place` is above 0. A memo would allocate on each frame of a pull.
    showing: Signal<bool>,
    /// In dp per second.
    speed: Cell<f32>,
    frame: RefCell<RestFrame>,
    scale: Signal<f32>,
    reduce_motion: Signal<bool>,
    /// Springs the indicator to [`Pull::target`].
    spring: Ticker,
}

impl Pull {
    /// Made in the scope the view is built in. A refresh that already runs shows at once.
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

    /// `pulled` is 0 once no drag holds the content.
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

    /// Asks for a refresh when the finger lets go far enough down.
    pub(crate) fn let_go(&self, pulled: f32) {
        if place_of(pulled - self.ignored.get()) >= REFRESH_TRIGGER_DP {
            self.ask();
        }
    }

    /// Adds the refresh action for screen readers. An action with an empty name is not in the tree,
    /// so it goes while a refresh runs.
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

    /// Where the indicator belongs now.
    fn target(&self) -> f32 {
        if self.refreshing.get_untracked() {
            return REFRESH_TRIGGER_DP;
        }
        place_of(self.pulled.get() - self.ignored.get())
    }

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

    /// Returns whether it still moves.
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
        // The target can come nearer under a fast spring.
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
