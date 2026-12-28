//! [`animated_size`], and the height animation it shares with `animated_show`.

use std::cell::Cell;
use std::fmt;

use framebind_core::{
    Animated, BuildCx, Dimension, Direction, Easing, Edges, ElementId, LayoutFrame, LayoutStyle,
    Signal, SpringConfig, View, Visual, effect, signal,
};

use crate::progress::{Motion, Timing, follow};

/// A height too small to see. Core writes a frame signal only when an element moved by more than a
/// thousandth of a dp. Adding this makes it report the first layout of an empty child and the first
/// one after a change of [`Hold`].
pub(crate) const SEEN_DP: f32 = 1.0 / 256.0;

/// Sizes this close are equal. Measuring with and without a limit, or converting a padded width and
/// back, differs by rounding.
const SAME_SIZE_DP: f32 = 0.01;

/// A box that animates to its child's size. Made by [`animated_size`].
#[must_use]
pub struct AnimatedSize {
    child: Box<dyn FnOnce(&mut BuildCx) -> ElementId>,
    timing: Timing,
}

impl fmt::Debug for AnimatedSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnimatedSize").finish_non_exhaustive()
    }
}

/// Animates to the size of `child` when that changes, so that its neighbours move along instead of
/// jumping. It corresponds to Compose's `animateContentSize`.
///
/// The child is laid out at its new size at once, from the top start corner. The view clips what
/// does not fit, also at rest, so a shadow of the child is cut off. Clipped parts take no taps. The
/// first layout takes the child's size without a motion.
///
/// Width and height move together. In a column that stretches its children only the height moves.
/// The view is as high as the child: a row does not stretch it, a `grow` of the child stops at it,
/// and a child higher than its parent is not shrunk. The view has no accessibility node of its own.
///
/// Unlike in Compose, the moving size is not held to the parent's limits. If those shrink during a
/// motion, the view can be larger than its parent until it arrives.
///
/// The default is Compose's spring, with stiffness 400 and no bounce. It ends 1 px from its target.
/// [`duration_ms`](AnimatedSize::duration_ms) and [`easing`](AnimatedSize::easing) make it a tween
/// and [`spring`](AnimatedSize::spring) sets another spring. The later call counts. A change during
/// a motion continues from the size on screen, and a spring keeps its speed.
///
/// Each frame of a motion lays out again. With
/// [`Env::reduce_motion`](framebind_core::Env::reduce_motion) a new size is taken at once.
///
/// ```
/// use framebind_core::{BuildCx, ElementId, View};
/// use framebind_motion::animated_size;
///
/// fn card() -> impl View {
///     animated_size(|cx: &mut BuildCx| -> ElementId { cx.element() }).duration_ms(200)
/// }
/// ```
pub fn animated_size(child: impl View + 'static) -> AnimatedSize {
    AnimatedSize {
        child: Box::new(move |cx| child.build(cx)),
        timing: Timing::DEFAULT,
    }
}

impl AnimatedSize {
    /// Makes the motion a tween of `duration_ms` ms. 0 changes at once. The default easing is
    /// [`Easing::FastOutSlowIn`].
    pub fn duration_ms(mut self, duration_ms: u32) -> Self {
        self.timing.set_duration_ms(duration_ms);
        self
    }

    /// Makes the motion a tween along `easing`. The default duration is
    /// [`DEFAULT_MOTION_MS`](crate::DEFAULT_MOTION_MS).
    pub fn easing(mut self, easing: Easing) -> Self {
        self.timing.set_easing(easing);
        self
    }

    /// Makes the motion a spring of `config` and drops a tween set before. A bouncing spring takes
    /// the box past the child's size and back.
    pub fn spring(mut self, config: SpringConfig) -> Self {
        self.timing = Timing::spring(config);
        self
    }
}

impl View for AnimatedSize {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let motion = self.timing.motion();
        let slot = cx.element();
        cx.bind_visual(slot, || Visual::default().clip(true));
        // `line` keeps the content's height in a lower slot. As a row, `whole` keeps the content's
        // width in a narrower one.
        let (line, whole) = (cx.element(), cx.element());
        let child = (self.child)(cx);
        cx.set_children(whole, &[child]);
        cx.set_children(line, &[whole]);
        cx.set_children(slot, &[line]);

        let laid_out = cx.frame_signal(whole);
        let sides = Sides::new(cx, motion, laid_out);
        cx.bind_layout(slot, move || sides.slot_layout());
        cx.bind_layout(line, move || LayoutStyle {
            direction: if sides.hold.get() == Hold::Content {
                Direction::Row
            } else {
                Direction::Column
            },
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        cx.bind_layout(whole, move || LayoutStyle {
            width: if sides.hold.get() == Hold::Goal {
                Dimension::Dp(sides.goal_width.get())
            } else {
                Dimension::Auto
            },
            min_height: Dimension::Dp(SEEN_DP),
            padding: Edges {
                bottom: if sides.hold.get() == Hold::Content {
                    SEEN_DP
                } else {
                    0.0
                },
                ..Edges::ZERO
            },
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        slot
    }
}

/// How wide the child of an [`AnimatedSize`] is laid out. A child's width can depend on the width
/// it is offered, as with a text that wraps, so it is not measured in a box whose width is moving.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hold {
    /// The width is at rest, and the child is laid out as without the helper.
    No,
    /// The width moves, and the child is as wide as its content. A change of the content is seen at
    /// once.
    Content,
    /// The width moves, and the child keeps the width its parent decided: a wrapped text, or a
    /// child that fills its parent. A later change of that width is seen when the box arrives.
    Goal,
}

/// The animated width and height of an [`AnimatedSize`].
#[derive(Clone, Copy)]
struct Sides {
    goal_width: Signal<f32>,
    goal_height: Signal<f32>,
    width: Animated,
    height: Animated,
    hold: Signal<Hold>,
    /// The child was laid out once. From then on the box has a height of its own. The child's
    /// height is not limited by it, so it can always be measured.
    laid_out: Signal<bool>,
}

impl Sides {
    /// `whole` is the frame of the box around the child.
    fn new(cx: &BuildCx, motion: Motion, whole: Signal<LayoutFrame>) -> Sides {
        let (goal_width, goal_height) = (signal(0.0), signal(0.0));
        let sides = Sides {
            goal_width,
            goal_height,
            width: follow_size(cx, goal_width, motion),
            height: follow_size(cx, goal_height, motion),
            hold: signal(Hold::No),
            laid_out: signal(false),
        };
        effect(move || {
            if sides.hold.get() != Hold::No && sides.width.get() == sides.goal_width.get() {
                sides.hold.set(Hold::No);
            }
        });
        let content = Cell::new(Content::Unknown);
        effect(move || {
            let whole = whole.get();
            if let Some(height) = seen_height(whole.h) {
                sides.follow_child((whole.w, height), &content);
            }
        });
        sides
    }

    fn slot_layout(self) -> LayoutStyle {
        sized(
            (self.hold.get() != Hold::No).then(|| self.width.get()),
            self.laid_out.get().then(|| self.height.get()),
        )
    }

    /// Takes the size the child was just laid out at as the goal. Changing the hold lays out again
    /// before the frame is painted, which calls this again.
    fn follow_child(self, (width, height): (f32, f32), content: &Cell<Content>) {
        match self.hold.get_untracked() {
            Hold::Goal => {
                take(self.height, self.goal_height, height);
            }
            Hold::No => self.take_free_size((width, height), content),
            Hold::Content => {
                let goal = self.goal_width.get_untracked();
                let same = same_size(width, goal);
                match content.get() {
                    Content::Fits(widest) if width > widest + SAME_SIZE_DP => {
                        // The parent may not have the room.
                        content.set(Content::Wide(width));
                        self.hold.set(Hold::No);
                        return;
                    }
                    Content::Fits(_) => {}
                    _ if same => content.set(Content::Fits(goal)),
                    _ => {
                        // The parent decided the child's width.
                        self.hold.set(Hold::Goal);
                        return;
                    }
                }
                if !same {
                    self.goal_width.set(width);
                }
                // Less the padding of `whole`.
                take(self.height, self.goal_height, height - SEEN_DP);
            }
        }
    }

    /// [`follow_child`](Sides::follow_child) for a child laid out with no hold.
    fn take_free_size(self, (width, height): (f32, f32), content: &Cell<Content>) {
        let seen = content.replace(Content::Unknown);
        if !self.laid_out.get_untracked() {
            self.laid_out.set(true);
            jump(self.width, self.goal_width, width);
            jump(self.height, self.goal_height, height);
            return;
        }
        take(self.height, self.goal_height, height);
        if take(self.width, self.goal_width, width) {
            self.hold.set(match seen {
                Content::Wide(wide) if !same_size(wide, width) => Hold::Goal,
                _ => Hold::Content,
            });
        }
    }
}

/// What is known of the width of the child's content.
#[derive(Clone, Copy, PartialEq)]
enum Content {
    /// Nothing until the next layout with [`Hold::Content`].
    Unknown,
    /// It is the child's width, and the parent has room for this much.
    Fits(f32),
    /// It grew to this during a motion. The next layout with no hold tells whether it fits.
    Wide(f32),
}

fn same_size(a: f32, b: f32) -> bool {
    (a - b).abs() <= SAME_SIZE_DP
}

/// The child's height, from the `height` of a box that is at least [`SEEN_DP`] high. `None` before
/// the first layout.
pub(crate) fn seen_height(height: f32) -> Option<f32> {
    (height > 0.0).then_some(if height > SEEN_DP { height } else { 0.0 })
}

/// Makes `size` the goal of a side and returns whether that starts a motion. A size that differs
/// from the one on screen by rounding only is taken at once.
fn take(side: Animated, goal: Signal<f32>, size: f32) -> bool {
    let moves = !same_size(side.get_untracked(), size);
    if moves {
        set_if_changed(goal, size);
    } else {
        jump(side, goal, size);
    }
    moves
}

/// Puts a side at `size` with no motion.
pub(crate) fn jump(side: Animated, goal: Signal<f32>, size: f32) {
    if goal.get_untracked() == size {
        side.snap_to_target();
    } else {
        // `set_position` starts an animation. Writing the goal runs the effect of `follow` that
        // ends it.
        side.set_position(size);
        goal.set(size);
    }
}

/// Skips an equal write, which would run the signal's readers again.
pub(crate) fn set_if_changed<T: Copy + PartialEq + 'static>(signal: Signal<T>, value: T) {
    if signal.get_untracked() != value {
        signal.set(value);
    }
}

/// Animates a side of a box, in dp, to `goal`. A spring ends 1 px from it, as in Compose
/// (`IntSize.VisibilityThreshold`).
pub(crate) fn follow_size(cx: &BuildCx, goal: Signal<f32>, motion: Motion) -> Animated {
    let env = cx.env();
    let one_px = move || 1.0 / env.scale.get_untracked();
    follow(move || goal.get(), motion, one_px, env.reduce_motion)
}

/// The layout of a box with the given sides. `None` takes the content's.
pub(crate) fn sized(width: Option<f32>, height: Option<f32>) -> LayoutStyle {
    let side = |length: Option<f32>| length.map_or(Dimension::Auto, Dimension::Dp);
    LayoutStyle {
        width: side(width),
        height: side(height),
        ..LayoutStyle::default()
    }
}
