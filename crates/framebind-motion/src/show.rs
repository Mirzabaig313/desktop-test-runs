//! A child that fades in and grows into its place when it is shown, and the other way when it is
//! hidden.

use std::fmt;

use framebind_core::{
    Animated, BuildCx, Dimension, Easing, ElementId, LayoutFrame, LayoutStyle, Memo, Position,
    Signal, Transform, View, Visual, effect, memo, signal, untrack,
};

use crate::progress::{Motion, Timing, progress};
use crate::size::{SEEN_DP, follow_size, jump, seen_height, set_if_changed, sized};

/// A child shown and hidden with motion: see [`animated_show`].
#[must_use]
pub struct AnimatedShow {
    cond: Box<dyn Fn() -> bool>,
    make: Box<dyn Fn(&mut BuildCx) -> ElementId>,
    fade: bool,
    expand: bool,
    timing: Timing,
}

/// The name alone: the rest is the app's closures.
impl fmt::Debug for AnimatedShow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnimatedShow").finish_non_exhaustive()
    }
}

/// A view that builds `make`'s child when `cond` turns true, fades it in and grows its height
/// from 0, and when `cond` turns false fades it out, shrinks its height to 0 and disposes it. A
/// child that is there from the start does not move.
///
/// The defaults are those of Compose's `AnimatedVisibility` in a `Column`. Both motions are its
/// spring (`spring(stiffness = Spring.StiffnessMediumLow)`: stiffness 400, no bounce). The fade
/// ends 0.01 from its target, about 330 ms from rest, and the height 1 px from its own, about
/// 390 ms for 100 dp on a phone. [`duration_ms`](AnimatedShow::duration_ms) or
/// [`easing`](AnimatedShow::easing) make both a tween instead. A change that comes during a
/// motion goes on from where the value is, and a spring keeps its speed.
/// [`fade`](AnimatedShow::fade) and [`expand`](AnimatedShow::expand) turn each motion off.
///
/// `cond` runs in a memo: it follows every signal it reads, and only a change of its answer
/// starts a motion. A signal that `make` reads while it builds does not rebuild the child: read
/// signals in the child's own bindings. When `cond` turns true during an exit, the same child
/// comes back from where it is. Once the exit has ended the child is gone with its bindings,
/// handlers and tickers, and the next one is built anew.
///
/// **A child that is leaving is still there.** As in Compose's `AnimatedVisibility`, it takes
/// taps, keeps the keyboard focus and stays in the accessibility tree until it is disposed at
/// the end of both motions (the tree leaves it out sooner, once its opacity is 0). A handler that
/// must not run twice (a "Delete" button that hides its own row) checks its state itself.
///
/// While nothing is shown the view is an absolutely placed box of no size, which a parent's flow
/// skips: a column's gap does not count it. While the child is there, leaving included, the view
/// is a plain column around it, so a `grow` the child asks for stops at that column. It has no
/// accessibility node of its own.
///
/// It asks for frames only while it moves. With
/// [`Env::reduce_motion`](framebind_core::Env::reduce_motion) the child is shown and gone at
/// once.
///
/// ```
/// use framebind_core::{BuildCx, ElementId, Signal, View};
/// use framebind_motion::animated_show;
///
/// fn details(open: Signal<bool>) -> impl View {
///     let body = || |cx: &mut BuildCx| -> ElementId { cx.element() };
///     animated_show(move || open.get(), body).duration_ms(200)
/// }
/// ```
pub fn animated_show<V: View + 'static>(
    cond: impl Fn() -> bool + 'static,
    make: impl Fn() -> V + 'static,
) -> AnimatedShow {
    AnimatedShow {
        cond: Box::new(cond),
        make: Box::new(move |cx| make().build(cx)),
        fade: true,
        expand: true,
        timing: Timing::DEFAULT,
    }
}

impl AnimatedShow {
    /// Whether the child's opacity moves; true by default. With this and
    /// [`expand`](AnimatedShow::expand) false nothing moves, and the child is shown and gone at
    /// once.
    pub fn fade(mut self, fade: bool) -> Self {
        self.fade = fade;
        self
    }

    /// Whether the height moves; true by default. It goes from 0 to the child's as it is shown
    /// and back to 0 as it is hidden, so what follows it moves along instead of jumping. The
    /// child is laid out at its whole height with its bottom edge at the bottom of the part that
    /// shows, so that edge comes first, and it is clipped to that part; what is clipped takes no
    /// taps. Each frame of the motion lays out again. The width is the child's from the first
    /// frame, in a row too. A shown child at rest that changes its height does so at once; see
    /// [`animated_size`](crate::animated_size) for that motion. A child with no height, an
    /// absolutely placed one for example, has nothing to grow: it is there whole, and fades.
    ///
    /// Where the parent is too low for the child, the child is shrunk to fit only once it is
    /// whole: it comes in at its own height, and leaves at the one it had.
    ///
    /// With false the child has its whole place from its first frame to its last.
    pub fn expand(mut self, expand: bool) -> Self {
        self.expand = expand;
        self
    }

    /// Makes the motion a tween of `duration_ms` ms instead of the spring; 0 changes at once.
    /// Along [`Easing::FastOutSlowIn`] unless [`easing`](AnimatedShow::easing) says otherwise.
    pub fn duration_ms(mut self, duration_ms: u32) -> Self {
        self.timing.set_duration_ms(duration_ms);
        self
    }

    /// Makes the motion a tween along `easing`, in both directions, instead of the spring.
    /// [`DEFAULT_MOTION_MS`](crate::DEFAULT_MOTION_MS) long unless
    /// [`duration_ms`](AnimatedShow::duration_ms) says otherwise.
    pub fn easing(mut self, easing: Easing) -> Self {
        self.timing.set_easing(easing);
        self
    }
}

impl View for AnimatedShow {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let motion = self.timing.motion();
        let (cond, make) = (self.cond, self.make);
        let shown = memo(cond);
        let reduce_motion = cx.env().reduce_motion;
        let opacity = self.fade.then(|| progress(shown, motion, reduce_motion));
        let slot = cx.element();
        let present = signal(shown.get_untracked());
        let height = self
            .expand
            .then(|| Height::new(cx, slot, (shown, present), motion));
        follow_presence(present, shown, opacity, height);

        cx.bind_visual(slot, move || {
            Visual::default()
                .opacity(opacity.map_or(1.0, |opacity| opacity.get()))
                .clip(height.is_some_and(|height| !height.rests.get()))
        });
        cx.bind_layout(slot, move || match height {
            _ if !present.get() => absent_layout(),
            Some(height) if !height.rests.get() => sized(None, Some(height.at.get())),
            _ => LayoutStyle::default(),
        });
        let parent = height.map_or(slot, |height| height.whole);
        cx.bind_children(parent, move |cx| {
            if present.get() {
                vec![untrack(|| make(cx))]
            } else {
                Vec::new()
            }
        });
        slot
    }
}

/// The height of an [`AnimatedShow`] that moves.
#[derive(Clone, Copy)]
struct Height {
    /// The one child of the slot: a box that keeps its content's height however low the slot is.
    whole: ElementId,
    at: Animated,
    goal: Signal<f32>,
    /// The laid-out box of `whole`.
    natural: Signal<LayoutFrame>,
    /// The child is shown whole: the slot holds no height and is as high as the child.
    rests: Signal<bool>,
}

impl Height {
    fn new(
        cx: &mut BuildCx,
        slot: ElementId,
        (shown, present): (Memo<bool>, Signal<bool>),
        motion: Motion,
    ) -> Height {
        let whole = cx.element();
        cx.set_children(slot, &[whole]);
        let natural = cx.frame_signal(whole);
        let goal = signal(0.0);
        let height = Height {
            whole,
            at: follow_size(cx, goal, motion),
            goal,
            natural,
            // True from the start for a child that is there from the start: its first layout,
            // which gives `goal` its first value, is no motion.
            rests: signal(shown.get_untracked()),
        };
        effect(move || height.follow_child(shown));
        cx.bind_layout(whole, move || {
            if present.get() {
                height.whole_layout(shown.get())
            } else {
                // With no height, which tells the next child's first layout from this one's last.
                LayoutStyle::default()
            }
        });
        cx.bind_transform(slot, move || {
            if height.rests.get() {
                Transform::IDENTITY
            } else {
                Transform::translate(0.0, height.at.get() - natural.get().h)
            }
        });
        height
    }

    /// The layout of `whole` while there is a child.
    fn whole_layout(self, shown: bool) -> LayoutStyle {
        let rests = self.rests.get();
        LayoutStyle {
            // A child that leaves keeps the height it had, also where its parent had shrunk it:
            // its whole height would move it under the box's edge.
            height: if rests || shown {
                Dimension::Auto
            } else {
                Dimension::Dp(self.natural.get_untracked().h)
            },
            min_height: Dimension::Dp(if rests { 0.0 } else { SEEN_DP }),
            // At rest the child shrinks with its parent as it does without this box.
            shrink: if rests { 1.0 } else { 0.0 },
            ..LayoutStyle::default()
        }
    }

    /// Takes as the goal what is shown: the child's whole height, or nothing.
    fn follow_child(self, shown: Memo<bool>) {
        if !shown.get() {
            self.goal.set(0.0);
            return;
        }
        let Some(natural) = seen_height(self.natural.get().h) else {
            return;
        };
        if self.rests.get_untracked() {
            jump(self.at, self.goal, natural);
        } else {
            set_if_changed(self.goal, natural);
        }
    }

    /// Notes whether the child is shown whole: once it was laid out and the height got to its
    /// goal, which is 0 for a child with no height. Such a child stays whole while it leaves too:
    /// it has no height to lose, and a clip would hide it before it faded.
    fn note_rest(self, shown: bool, there: bool) {
        let (at, goal) = (self.at.get(), self.goal.get());
        let rested = self.rests.get_untracked();
        let rests = if shown {
            rested || (at == goal && self.natural.get().h > 0.0)
        } else {
            rested && there && at == 0.0
        };
        set_if_changed(self.rests, rests);
    }
}

/// Keeps `present`, whether the child exists: while it is shown, and after that until both
/// motions have ended. It goes by the values on screen, not by a timer: a stalled frame moves a
/// value by a bounded step, while a timer would end with the child still visible. A signal
/// written at the two ends, not a memo of the values: a memo would make each frame check
/// everything that reads it.
fn follow_presence(
    present: Signal<bool>,
    shown: Memo<bool>,
    opacity: Option<Animated>,
    height: Option<Height>,
) {
    effect(move || {
        let shown = shown.get();
        // The opacity is read during an exit only, so that a fade in costs no look at it here.
        let there = shown
            || opacity.is_some_and(|opacity| opacity.get() > 0.0)
            || height.is_some_and(|height| height.at.get() > 0.0);
        if let Some(height) = height {
            height.note_rest(shown, there);
        }
        set_if_changed(present, there);
    });
}

/// The slot with no child: out of its parent's flow, with no size.
fn absent_layout() -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        width: Dimension::Dp(0.0),
        height: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    }
}
