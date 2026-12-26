//! A box that moves to its child's size instead of jumping to it, and the pieces of it that
//! `animated_show` moves its own height with.

use std::cell::Cell;
use std::fmt;

use framebind_core::{
    Animated, BuildCx, Dimension, Direction, Easing, Edges, ElementId, LayoutFrame, LayoutStyle,
    Signal, SpringConfig, View, Visual, effect, signal,
};

use crate::progress::{Motion, Timing, follow};

/// A height too small to see. Core writes a frame signal once a layout moved its element by more
/// than a thousandth of a dp, and this much makes sure of it where a size must not go unseen: the
/// first layout of a child with no size, and the first one after a change of [`Hold`].
pub(crate) const SEEN_DP: f32 = 1.0 / 256.0;

/// Sizes this close are one size: what a child measures with and without a limit, or in a row
/// that turns its content's width into its own and back, differs by rounding.
const SAME_SIZE_DP: f32 = 0.01;

/// A box that follows its child's size with motion: see [`animated_size`].
#[must_use]
pub struct AnimatedSize {
    child: Box<dyn FnOnce(&mut BuildCx) -> ElementId>,
    timing: Timing,
}

/// The name alone: the rest is the app's closures.
impl fmt::Debug for AnimatedSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnimatedSize").finish_non_exhaustive()
    }
}

/// A view around `child` that moves to the child's size when that changes, so what lies next to
/// it moves along instead of jumping. It is Compose's `animateContentSize`.
///
/// The child is laid out at its new size at once, from the top start corner, and the view shows
/// the part of it that fits: it clips what the child draws outside it, at rest too (a shadow of
/// the child, say), and what is clipped takes no taps. Width and height move at the same time;
/// in a column that stretches its children the width is the column's, and the height alone
/// moves. The view is as high as the child: a row that stretches its children does not stretch
/// it, a `grow` the child asks for stops at it, and a child higher than its parent is not shrunk
/// to fit. It has no accessibility node of its own.
///
/// Compose also holds the moving size to the parent's limits. Here the child is held to the
/// limits there were when the motion started, or at rest, and the box around it can be larger
/// than its parent on the way: after a window got narrower, say. Limits that change during a
/// motion of the width reach the child when the box arrives.
///
/// The motion is Compose's default for a size (`spring(stiffness = Spring.StiffnessMediumLow)`:
/// stiffness 400, no bounce), which ends 1 px from its target, about 390 ms from rest for 100 dp
/// on a phone. [`duration_ms`](AnimatedSize::duration_ms) or [`easing`](AnimatedSize::easing)
/// make it a tween, and [`spring`](AnimatedSize::spring) another spring; the later call counts. A
/// change that comes during a motion goes on from the size on screen, and a spring keeps its
/// speed.
///
/// The first layout takes the child's size at once, an empty child's size of 0 included.
///
/// Each frame of a motion lays out again. At rest it asks for no frame and lays out nothing.
/// With [`Env::reduce_motion`](framebind_core::Env::reduce_motion) it takes each new size at
/// once.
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
    /// Makes the motion a tween of `duration_ms` ms instead of the spring; 0 changes at once.
    /// Along [`Easing::FastOutSlowIn`] unless [`easing`](AnimatedSize::easing) says otherwise.
    pub fn duration_ms(mut self, duration_ms: u32) -> Self {
        self.timing.set_duration_ms(duration_ms);
        self
    }

    /// Makes the motion a tween along `easing` instead of the spring.
    /// [`DEFAULT_MOTION_MS`](crate::DEFAULT_MOTION_MS) long unless
    /// [`duration_ms`](AnimatedSize::duration_ms) says otherwise.
    pub fn easing(mut self, easing: Easing) -> Self {
        self.timing.set_easing(easing);
        self
    }

    /// Makes the motion a spring of `config`, in place of the default one or of a tween set
    /// before. One that bounces takes the box past the child's size and back.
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
        // `line` keeps its content's height however low the slot is, and as a row, `whole` keeps
        // its content's width however narrow the slot is.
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

/// How wide the child of an [`AnimatedSize`] is laid out. Its width depends on the width it is
/// offered (a text wraps there), so it is not read in a box whose width is on its way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hold {
    /// The width is at rest: the box holds none, and the child has the width it has without the
    /// helper.
    No,
    /// The width moves, and the child is as wide as its content, which is its width without the
    /// helper too. A content that changes meanwhile is seen at once.
    Content,
    /// The width moves, and the child is held at the width found for it with no hold, where its
    /// parent decides it: a wrapped text, or a child that fills its parent. What changes that
    /// width meanwhile is found when the box gets there, and moves it on.
    Goal,
}

/// The width and height of an [`AnimatedSize`] on their way to the child's.
#[derive(Clone, Copy)]
struct Sides {
    goal_width: Signal<f32>,
    goal_height: Signal<f32>,
    width: Animated,
    height: Animated,
    hold: Signal<Hold>,
    /// The child was laid out once. Its height, which nothing limits, is its own at every
    /// moment, so from then on the box holds a height, at rest too.
    laid_out: Signal<bool>,
}

impl Sides {
    /// `whole` is the laid-out box around the child.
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

    /// Takes a size the child was just laid out at as the goal. A change of the hold lays out
    /// again before the frame is painted, and brings this back.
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
                        // It is the parent that gave the child its width.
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
    /// The next layout with [`Hold::Content`] tells whether it is the width found.
    Unknown,
    /// It is the child's width, and the parent has room for this much.
    Fits(f32),
    /// It grew to this on the way, and the next layout with no hold tells whether that fits.
    Wide(f32),
}

fn same_size(a: f32, b: f32) -> bool {
    (a - b).abs() <= SAME_SIZE_DP
}

/// The height of a child whose box, laid out at `height`, is at least [`SEEN_DP`] high: `None`
/// before its first layout, and 0 for a child with no height.
pub(crate) fn seen_height(height: f32) -> Option<f32> {
    (height > 0.0).then_some(if height > SEEN_DP { height } else { 0.0 })
}

/// Makes `size` the goal of a side, and says whether that moves it. A size that differs from the
/// one on screen by rounding only is taken at once, so a box that has arrived stays at rest.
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
        // `set_position` starts an animation, and the effect of `follow` that ends one at its goal
        // runs on the write after it.
        side.set_position(size);
        goal.set(size);
    }
}

/// An equal write runs the signal's readers again, so one is left out.
pub(crate) fn set_if_changed<T: Copy + PartialEq + 'static>(signal: Signal<T>, value: T) {
    if signal.get_untracked() != value {
        signal.set(value);
    }
}

/// A side of a box, in dp, on its way to `goal`. A spring ends 1 px from it, where Compose ends
/// one on a size (`IntSize.VisibilityThreshold`).
pub(crate) fn follow_size(cx: &BuildCx, goal: Signal<f32>, motion: Motion) -> Animated {
    let env = cx.env();
    let one_px = move || 1.0 / env.scale.get_untracked();
    follow(move || goal.get(), motion, one_px, env.reduce_motion)
}

/// The layout of a box whose size moves: a side that is not given is the content's.
pub(crate) fn sized(width: Option<f32>, height: Option<f32>) -> LayoutStyle {
    let side = |length: Option<f32>| length.map_or(Dimension::Auto, Dimension::Dp);
    LayoutStyle {
        width: side(width),
        height: side(height),
        ..LayoutStyle::default()
    }
}
