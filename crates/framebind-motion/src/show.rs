//! [`animated_show`].

use std::fmt;

use framebind_core::{
    Animated, BuildCx, Dimension, Easing, ElementId, LayoutFrame, LayoutStyle, Memo, Position,
    Signal, Transform, View, Visual, effect, memo, signal, untrack,
};

use crate::progress::{Motion, Timing, progress};
use crate::size::{SEEN_DP, follow_size, jump, seen_height, set_if_changed, sized};

/// Shows and hides a child with a motion. Made by [`animated_show`].
#[must_use]
pub struct AnimatedShow {
    cond: Box<dyn Fn() -> bool>,
    make: Box<dyn Fn(&mut BuildCx) -> ElementId>,
    fade: bool,
    expand: bool,
    timing: Timing,
}

impl fmt::Debug for AnimatedShow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnimatedShow").finish_non_exhaustive()
    }
}

/// Shows the child of `make` while `cond` is true. The child fades in and grows from height 0 when
/// it appears, and does the reverse when it leaves. A child that is there from the start does not
/// move.
///
/// The defaults are those of Compose's `AnimatedVisibility` in a `Column`: springs with stiffness
/// 400 and no bounce. The fade ends 0.01 from its target and the height 1 px from its own.
/// [`duration_ms`](AnimatedShow::duration_ms) and [`easing`](AnimatedShow::easing) make both a
/// tween. [`fade`](AnimatedShow::fade) and [`expand`](AnimatedShow::expand) turn each off. A change
/// during a motion continues from the value on screen, and a spring keeps its speed.
///
/// `cond` runs in a memo, so only a change of its answer starts a motion. Signals that `make` reads
/// while it builds do not rebuild the child: read them in the child's own bindings. If `cond` turns
/// true during an exit, the same child comes back. After the exit it is disposed, and the next one
/// is built anew.
///
/// **A child that is leaving is still there.** As in Compose, it takes taps and keeps the keyboard
/// focus until both motions have ended. It stays in the accessibility tree until its opacity is 0.
/// A handler that must not run twice, such as a "Delete" button that hides its own row, has to
/// check its own state.
///
/// With no child the view is outside its parent's flow, so a column adds no gap for it. With one it
/// is a plain column around the child, and a `grow` of the child stops there. The view has no
/// accessibility node of its own.
///
/// With [`Env::reduce_motion`](framebind_core::Env::reduce_motion) the child appears and leaves at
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
    /// Whether the opacity moves, true by default.
    pub fn fade(mut self, fade: bool) -> Self {
        self.fade = fade;
        self
    }

    /// Whether the height moves, true by default. With false the child has its whole height from
    /// its first frame to its last.
    ///
    /// The child is laid out at its whole height and clipped, and its bottom edge shows first.
    /// Clipped parts take no taps. Each frame of the motion lays out again. The width does not
    /// move, and neither does a child without a height, such as an absolutely placed one.
    ///
    /// In a parent that is too low, the child is shrunk to fit only once it is fully shown.
    ///
    /// A shown child that changes its height does so at once. Use
    /// [`animated_size`](crate::animated_size) to animate that.
    pub fn expand(mut self, expand: bool) -> Self {
        self.expand = expand;
        self
    }

    /// Makes the motion a tween of `duration_ms` ms. 0 changes at once. The default easing is
    /// [`Easing::FastOutSlowIn`].
    pub fn duration_ms(mut self, duration_ms: u32) -> Self {
        self.timing.set_duration_ms(duration_ms);
        self
    }

    /// Makes the motion a tween along `easing`, in both directions. The default duration is
    /// [`DEFAULT_MOTION_MS`](crate::DEFAULT_MOTION_MS).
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

/// The animated height of an [`AnimatedShow`].
#[derive(Clone, Copy)]
struct Height {
    /// The only child of the slot. It keeps its content's height in a lower slot.
    whole: ElementId,
    at: Animated,
    goal: Signal<f32>,
    /// The frame of `whole`.
    natural: Signal<LayoutFrame>,
    /// The child is fully shown, and the slot is as high as the child.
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
            // The first layout of a child that is there from the start is no motion.
            rests: signal(shown.get_untracked()),
        };
        effect(move || height.follow_child(shown));
        cx.bind_layout(whole, move || {
            if present.get() {
                height.whole_layout(shown.get())
            } else {
                // No height, so that the first layout of the next child is seen as a change.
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
            // A leaving child keeps the height it had, even if its parent had shrunk it. At its
            // whole height it would jump up.
            height: if rests || shown {
                Dimension::Auto
            } else {
                Dimension::Dp(self.natural.get_untracked().h)
            },
            min_height: Dimension::Dp(if rests { 0.0 } else { SEEN_DP }),
            // At rest the child shrinks with its parent, as without this box.
            shrink: if rests { 1.0 } else { 0.0 },
            ..LayoutStyle::default()
        }
    }

    /// Sets the goal: the child's whole height, or 0 when it leaves.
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

    /// Updates `rests`: the child was laid out and the height is at its goal. A child with no
    /// height keeps resting while it leaves, because a clip would hide it before it has faded.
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

/// Keeps `present` true while the child is shown and until both motions have ended. It checks the
/// values instead of using a timer, which would end early after a stalled frame. A memo of the
/// values would check everything that reads it in each frame.
fn follow_presence(
    present: Signal<bool>,
    shown: Memo<bool>,
    opacity: Option<Animated>,
    height: Option<Height>,
) {
    effect(move || {
        let shown = shown.get();
        // Reads the opacity during an exit only, so that a fade in does not run this effect.
        let there = shown
            || opacity.is_some_and(|opacity| opacity.get() > 0.0)
            || height.is_some_and(|height| height.at.get() > 0.0);
        if let Some(height) = height {
            height.note_rest(shown, there);
        }
        set_if_changed(present, there);
    });
}

/// The slot with no child: no size, and outside its parent's flow.
fn absent_layout() -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        width: Dimension::Dp(0.0),
        height: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    }
}
