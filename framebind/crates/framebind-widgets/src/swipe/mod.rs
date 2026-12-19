//! Swipe rows: content that a horizontal drag slides sideways, and that commits an action
//! when swiped far or fast enough (spec §5: swipe gestures on list rows).
//!
//! The slide is a paint translation of the content ([`BuildCx::bind_transform`]), so a swipe
//! repaints but never lays out. The release runs a [`SpringConfig::SNAPPY`] spring in a
//! [`ticker`], with time only from the pointer events and the frames.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    Axis, BackEvent, BuildCx, Direction, ElementId, FlingConfig, LayoutStyle, Offsets, PaintRect,
    PanEvent, PanPhase, Position, Semantics, Signal, SpringConfig, Ticker, Transform, View, Visual,
    effect, memo, signal, ticker,
};

use crate::TextValue;
use crate::button::{ButtonVariant, OnContainer, button};
use crate::containers::{fill_parent, raised_sheet};
use crate::look::theme_source;
use crate::scroll::{finite, rubber, unrubber};
use crate::settle::{RestFrame, SETTLE_PX, spring_toward, valid_scale};
use crate::theme::ColorRole;

/// A release past this share of the row's width commits.
const COMMIT_SHARE: f32 = 0.4;
/// A release faster than this (dp/s) towards a swipeable edge commits, once past
/// [`MIN_FLING_TRAVEL`].
const COMMIT_SPEED: f32 = 1_000.0;
/// How far (dp) a fast release must have moved the content to commit.
const MIN_FLING_TRAVEL: f32 = 8.0;
/// The furthest the content follows towards an edge with no handler, as a share of the width.
const MAX_RESISTED: f32 = 0.15;
const SPRING: SpringConfig = SpringConfig::SNAPPY;

/// A side a row is swiped towards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SwipeEdge {
    /// Towards the start of the line: to the left (the framework lays out left to right).
    Start,
    /// Towards the end of the line: to the right.
    End,
}

impl SwipeEdge {
    /// The sign of the content's x when it is swiped towards this edge.
    fn sign(self) -> f32 {
        match self {
            SwipeEdge::Start => -1.0,
            SwipeEdge::End => 1.0,
        }
    }

    /// Its place in a per-edge array: start, end.
    fn index(self) -> usize {
        match self {
            SwipeEdge::Start => 0,
            SwipeEdge::End => 1,
        }
    }
}

type Handler = Box<dyn FnMut()>;
type Label = Rc<dyn Fn() -> String>;

/// A swipe row: see [`swipe_row`].
pub struct SwipeRow {
    content: Box<dyn FnOnce(&mut BuildCx) -> ElementId>,
    start: Option<Handler>,
    end: Option<Handler>,
    start_label: Option<Label>,
    end_label: Option<Label>,
    /// The colour shown where the content uncovers the row while it is swiped towards each
    /// edge: start, end.
    backings: [Option<ColorRole>; 2],
}

/// A row whose `content` slides sideways under a horizontal drag. Give it an action per edge
/// with [`SwipeRow::on_swipe`]; a row without any only resists.
///
/// - The content follows the finger 1:1 towards an edge with a handler (at most the row's
///   width), and with rubber-band resistance towards one without (at most 15% of the width).
/// - On release it commits when the content moved past 40% of the row's width (unless the
///   finger was flinging it back faster than 1000 dp/s), or the finger was moving faster than
///   1000 dp/s towards that edge and the content had moved more than 8 dp. The finger's speed
///   is capped at `Env::fling`'s `max_speed`, as a scroll view's release is. It slides out to
///   the edge with a [`SpringConfig::SNAPPY`] spring, and once within half a physical pixel of it,
///   the edge's handler runs once. A handler that removes the row's item (in a list keyed by item,
///   see [`VirtualList::key`](crate::VirtualList::key)) takes the row with it; when the row is
///   still there at the next frame (the item was kept), the content springs back in from the
///   edge. A release that does not commit springs back to its place.
/// - Inside a vertical [`scroll_view`](crate::scroll_view) or
///   [`virtual_list`](crate::virtual_list), a drag that starts mostly horizontal swipes the row,
///   and one that starts mostly vertical scrolls the list (the gesture arena decides on the
///   first 8 dp). A tap on the content still taps it.
/// - A drag that catches the content springing back grabs it where it is. While it slides out
///   to commit, new drags are ignored, and taps on it are swallowed.
/// - The row clips its content to its own box while the content is off its place (at rest it
///   lies inside, and a focus ring around it shows whole). The row is laid out as its content
///   is (it wraps it); it takes the width its parent gives it.
/// - When the row is removed while it slides out, the handler does not run.
/// - [`SwipeRow::background`] gives an edge a colour, painted only while the content is off its
///   place, over the strip between the row's edge and the moved content (and one pixel under
///   the content's edge, so no seam shows at a fractional position). The row then comes in a
///   box with the background under it, laid out as the row is; that box is what the view builds.
///   The background assumes the content fills the row's box, as a list row does.
/// - Accessibility services cannot swipe: each edge with a handler is offered to them as an
///   action button on the row ([`BuildCx::accessibility_action`]), named by
///   [`SwipeRow::button_label`] ("Swipe start" or "Swipe end" without one). Activating it
///   runs the handler at once, with no slide; not while the row slides out to commit.
/// - **Keys:** those action buttons are no elements, so keyboard focus does not stop on them.
///   Instead the context-menu key ([`BuildCx::on_context_key`]), with the focus on the row's
///   content, opens a sheet over the row's end: the same actions as `Text` buttons in a
///   box in the look's sheet material and raised level, on top, the focus on its first. A button runs its action as
///   the service's does, closes the sheet and gives the focus back to the content; so does
///   Back, with no action. The focus or a press going elsewhere closes it too, leaving the
///   focus where it went. A row with no actions takes no context-menu key.
pub fn swipe_row<V: View + 'static>(content: V) -> SwipeRow {
    SwipeRow {
        content: Box::new(move |cx| content.build(cx)),
        start: None,
        end: None,
        start_label: None,
        end_label: None,
        backings: [None; 2],
    }
}

impl SwipeRow {
    /// Runs `f` when the row is swiped towards `edge` and released past the threshold. One
    /// handler per edge: a later call replaces the earlier one.
    pub fn on_swipe(mut self, edge: SwipeEdge, f: impl FnMut() + 'static) -> Self {
        let f: Handler = Box::new(f);
        match edge {
            SwipeEdge::Start => self.start = Some(f),
            SwipeEdge::End => self.end = Some(f),
        }
        self
    }

    /// Names the button that offers `edge`'s action to accessibility services, following what
    /// `label` reads ("Archive", "Delete"). It names nothing while the edge has no handler. One
    /// label per edge: a later call replaces the earlier one.
    pub fn button_label(mut self, edge: SwipeEdge, label: impl Into<TextValue>) -> Self {
        let label: Label = label.into().reader();
        match edge {
            SwipeEdge::Start => self.start_label = Some(label),
            SwipeEdge::End => self.end_label = Some(label),
        }
        self
    }

    /// Shows `role`'s colour where the content uncovers the row while it is off its place
    /// towards `edge`: a delete action's Danger red behind the row. Nothing is painted for it
    /// while the content is at its place. One background per edge: a later call replaces the
    /// earlier one. It is shown on an edge without a handler too, as far as the content
    /// follows there.
    pub fn background(mut self, edge: SwipeEdge, role: ColorRole) -> Self {
        self.backings[edge.index()] = Some(role);
        self
    }
}

/// What moves the content.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    Idle,
    /// Following the finger: the unresisted x is `from + (finger − at)`, where `from` is the
    /// unresisted x at the claim and `at` the finger's x then (dp from its `Down`).
    Dragging {
        from: f32,
        at: f32,
    },
    /// Springing back to 0.
    Returning,
    /// Sliding out towards `edge`.
    Committing {
        edge: SwipeEdge,
    },
}

/// What a frame of motion ended in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Moving,
    Stopped,
    /// Slid out towards this edge: its handler runs now, and the content springs back from
    /// there unless the row goes.
    Committed(SwipeEdge),
}

/// The swipe physics, with no signals: the view feeds it events and frames.
#[derive(Debug)]
struct Swipe {
    /// The content's x, in dp.
    x: f32,
    /// Its velocity, in dp/s.
    v: f32,
    /// The row's width (0 until it is laid out: nothing commits then).
    width: f32,
    /// Which edges have a handler.
    start: bool,
    end: bool,
    motion: Motion,
    /// Physical pixels per dp, for the spring's rest rule; 1 until the row says.
    scale: f32,
    /// The frame the spring's rest is judged by.
    frame: RestFrame,
}

impl Swipe {
    fn new(start: bool, end: bool) -> Swipe {
        Swipe {
            x: 0.0,
            v: 0.0,
            width: 0.0,
            start,
            end,
            motion: Motion::Idle,
            scale: 1.0,
            frame: RestFrame::new(),
        }
    }

    /// The physical pixels per dp the row is drawn at (1 when it is not a positive number).
    fn set_scale(&mut self, scale: f32) {
        self.scale = valid_scale(scale);
    }

    /// Whether the content can be swiped towards the side of x's `sign`.
    fn swipeable(&self, sign: f32) -> bool {
        if sign < 0.0 { self.start } else { self.end }
    }

    fn cap(&self) -> f32 {
        self.width * MAX_RESISTED
    }

    /// The x shown for an unresisted x `raw`.
    fn band(&self, raw: f32) -> f32 {
        let sign = raw.signum();
        if raw == 0.0 {
            0.0
        } else if self.swipeable(sign) {
            sign * raw.abs().min(self.width)
        } else {
            sign * rubber(raw.abs(), self.cap())
        }
    }

    /// The inverse of [`Swipe::band`], for a grab: the unresisted x that shows `x`.
    fn unband(&self, x: f32) -> f32 {
        let sign = x.signum();
        if x == 0.0 || self.swipeable(sign) {
            x
        } else {
            sign * unrubber(x.abs(), self.cap())
        }
    }

    /// Whether the content is moving by itself or held (taps on it are swallowed then).
    fn busy(&self) -> bool {
        !matches!(self.motion, Motion::Idle)
    }

    /// The pan claimed with the finger at `at`: the content is grabbed where it is, unless it
    /// is sliding out. Returns whether the drag is followed.
    fn drag_start(&mut self, at: f32) -> bool {
        if matches!(self.motion, Motion::Committing { .. }) {
            return false;
        }
        self.motion = Motion::Dragging {
            from: self.unband(self.x),
            at: finite(at),
        };
        self.v = 0.0;
        true
    }

    /// The finger moved to `at`. Not finite, or not dragging: ignored.
    fn drag_to(&mut self, at: f32) {
        if !at.is_finite() {
            return;
        }
        if let Motion::Dragging { from, at: start } = self.motion {
            self.x = self.band(from + (at - start));
        }
    }

    /// The finger lifted, moving at `vx` dp/s, capped at `fling`'s `max_speed` as a scroll
    /// view's release is (checked here: an app can write bad limits into `Env::fling`). Returns
    /// whether the content moves on (a frame ticker is needed). Ignored unless dragging.
    fn release(&mut self, vx: f32, fling: FlingConfig) -> bool {
        if !matches!(self.motion, Motion::Dragging { .. }) {
            return self.busy();
        }
        let max = fling.checked().max_speed;
        let v = finite(vx).clamp(-max, max);
        let sign = self.x.signum();
        // Past the share, unless flung back hard.
        let far = self.x.abs() > COMMIT_SHARE * self.width && v * sign > -COMMIT_SPEED;
        let fast = v * sign > COMMIT_SPEED && self.x.abs() > MIN_FLING_TRAVEL;
        let commit = self.width > 0.0 && self.x != 0.0 && self.swipeable(sign) && (far || fast);
        self.v = v;
        self.motion = if commit {
            let edge = if sign < 0.0 {
                SwipeEdge::Start
            } else {
                SwipeEdge::End
            };
            Motion::Committing { edge }
        } else {
            Motion::Returning
        };
        if !commit && self.x == 0.0 && v == 0.0 {
            self.motion = Motion::Idle;
            return false;
        }
        true
    }

    /// The pan was cancelled: back to the start.
    fn cancel(&mut self) -> bool {
        if !matches!(self.motion, Motion::Dragging { .. }) {
            return self.busy();
        }
        self.v = 0.0;
        self.motion = if self.x == 0.0 {
            Motion::Idle
        } else {
            Motion::Returning
        };
        self.busy()
    }

    /// Moves on by `dt_ms`.
    fn step(&mut self, dt_ms: f32) -> Step {
        let dt_ms = finite(dt_ms).max(0.0);
        let target = match self.motion {
            Motion::Idle | Motion::Dragging { .. } => return Step::Stopped,
            Motion::Returning => 0.0,
            Motion::Committing { edge } => edge.sign() * self.width,
        };
        let rest_ms = self.frame.judge_by(dt_ms);
        let moving = spring_toward(
            SPRING,
            &mut self.x,
            &mut self.v,
            target,
            (dt_ms, rest_ms),
            self.scale,
        );
        // Within half a pixel of the edge (or past it, under the clip): out, without waiting
        // for the spring's invisible tail.
        if let Motion::Committing { edge } = self.motion
            && (self.x - target) * edge.sign() * self.scale >= -SETTLE_PX
        {
            // Shown at the edge; from there it springs back in if the row stays.
            self.x = target;
            self.v = 0.0;
            self.motion = Motion::Returning;
            return Step::Committed(edge);
        }
        if !moving {
            self.motion = Motion::Idle;
            return Step::Stopped;
        }
        Step::Moving
    }

    /// The row's new width. A slide out retargets to the new edge.
    fn set_width(&mut self, w: f32) {
        self.width = finite(w).max(0.0);
        if matches!(self.motion, Motion::Dragging { .. } | Motion::Idle) {
            self.x = self.band(self.unband(self.x));
        }
    }
}

/// The swipe state shared by the row's handlers, effect and ticker.
struct Shared {
    swipe: RefCell<Swipe>,
    /// The content's x, as painted.
    x: Signal<f32>,
    start: RefCell<Option<Handler>>,
    end: RefCell<Option<Handler>>,
}

impl Shared {
    /// Writes the content's x to its signal when it changed.
    fn publish(&self) {
        // A handler that disposed the row (and the signal with it) leaves nothing to show.
        let Some(shown) = self.x.try_get_untracked() else {
            return;
        };
        let x = self.swipe.borrow().x;
        if shown.to_bits() != x.to_bits() {
            self.x.set(x);
        }
    }

    /// Runs `edge`'s action at once, with no slide, as a service or the context sheet asks;
    /// not while a slide out commits on its own, which would run it twice.
    fn run(&self, edge: SwipeEdge) {
        let committing = matches!(self.swipe.borrow().motion, Motion::Committing { .. });
        if !committing {
            self.commit(edge);
        }
    }

    /// Runs `edge`'s handler, with no borrow of the swipe held.
    fn commit(&self, edge: SwipeEdge) {
        let slot = match edge {
            SwipeEdge::Start => &self.start,
            SwipeEdge::End => &self.end,
        };
        // Taken out while it runs (no borrow is held, so it may drop the row), and put back
        // after, on a panic too.
        let mut lent = Lent {
            slot,
            handler: slot.borrow_mut().take(),
        };
        if let Some(h) = lent.handler.as_mut() {
            h();
        }
    }
}

/// Puts the content back in place when a handler panics: the panic stops the ticker, which
/// would leave the row out at the edge. Forgotten when the handler returns.
struct ResetOnUnwind<'a>(&'a Shared);

impl Drop for ResetOnUnwind<'_> {
    fn drop(&mut self) {
        if let Ok(mut swipe) = self.0.swipe.try_borrow_mut() {
            swipe.x = 0.0;
            swipe.v = 0.0;
            swipe.motion = Motion::Idle;
        }
        self.0.publish();
    }
}

/// A handler taken out of its slot while it runs: put back on drop (on unwind too).
struct Lent<'a> {
    slot: &'a RefCell<Option<Handler>>,
    handler: Option<Handler>,
}

impl Drop for Lent<'_> {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.slot.try_borrow_mut()
            && slot.is_none()
        {
            *slot = self.handler.take();
        }
    }
}

/// The context sheet of `row` (see [`swipe_row`]): its `actions` as text buttons in a
/// box in the look's sheet material and raised level over the row's end, on top, opened by the
/// context-menu key.
/// Returns the sheet, a child of `row` after `content`.
fn context_sheet(
    cx: &mut BuildCx,
    row: ElementId,
    content: ElementId,
    shared: &Rc<Shared>,
    actions: Vec<(SwipeEdge, Rc<dyn Fn() -> String>)>,
) -> ElementId {
    let env = cx.env();
    let (focus, press) = (env.focus, env.press);
    let open = signal(false);
    let sheet = sheet_box(cx, open);
    sheet_buttons(cx, sheet, open, (focus, content), shared, actions);
    close_when_focus_or_press_leaves(cx, sheet, open, focus, press);
    let sh = Rc::clone(shared);
    cx.on_context_key(row, move || {
        if !open.get_untracked() && !sh.swipe.borrow().busy() {
            open.set(true);
        }
    });
    sheet
}

/// The sheet's box: over the row's end, on top, a box in the look's sheet material and raised
/// level while `open`, nothing (no input, no node, no paint) while closed.
fn sheet_box(cx: &mut BuildCx, open: Signal<bool>) -> ElementId {
    let source = theme_source(cx);
    let sheet = cx.element();
    cx.set_on_top(sheet, true);
    cx.bind_layout(sheet, || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(0.0),
            end: Some(0.0),
            ..Offsets::default()
        },
        direction: Direction::Row,
        ..LayoutStyle::default()
    });
    cx.bind_pass_through(sheet, move || !open.get());
    // Closed, it is nothing: no empty group in the tree for every row.
    cx.bind_semantics(sheet, move || Semantics {
        hidden: !open.get(),
        ..Semantics::default()
    });
    cx.bind_visual(sheet, move || {
        if !open.get() {
            return Visual::default();
        }
        raised_sheet(&source.get())
    });
    sheet
}

/// The sheet's buttons, built while it is open: one per action, the first focused and
/// holding a Back handler that closes the sheet. `(focus, content)`: where a closing sheet
/// puts the focus back.
fn sheet_buttons(
    cx: &mut BuildCx,
    sheet: ElementId,
    open: Signal<bool>,
    (focus, content): (Signal<Option<ElementId>>, ElementId),
    shared: &Rc<Shared>,
    actions: Vec<(SwipeEdge, Rc<dyn Fn() -> String>)>,
) {
    // Closes the sheet; with `restore`, the focus goes back to the content.
    let close = move |restore: bool| {
        if open.get_untracked() {
            open.set(false);
        }
        if restore {
            focus.set(Some(content));
        }
    };
    let sh = Rc::clone(shared);
    cx.bind_children(sheet, move |cx| {
        if !open.get() {
            return Vec::new();
        }
        let buttons: Vec<ElementId> = actions
            .iter()
            .map(|(edge, label)| {
                let (edge, label, sh) = (*edge, Rc::clone(label), Rc::clone(&sh));
                button(move || label())
                    .variant(ButtonVariant::Plain)
                    .on_container(OnContainer::SHEET)
                    .on_tap(move || {
                        // Closed first: the action may remove the row.
                        close(true);
                        sh.run(edge);
                    })
                    .build(cx)
            })
            .collect();
        let first = buttons[0];
        // Back closes it, while it is open (its buttons go with it, and the handler too).
        cx.on_back(first, open, move |e| {
            if matches!(e, BackEvent::Invoked) {
                close(true);
            }
            true
        });
        focus.set(Some(first));
        buttons
    });
}

/// The focus or a press elsewhere closes the sheet, leaving the focus where it went.
fn close_when_focus_or_press_leaves(
    cx: &mut BuildCx,
    sheet: ElementId,
    open: Signal<bool>,
    focus: Signal<Option<ElementId>>,
    press: Signal<Option<ElementId>>,
) {
    let inside = cx.within(sheet);
    effect(move || {
        let now = focus.get();
        if open.get_untracked() && !now.is_some_and(&inside) {
            open.set(false);
        }
    });
    let inside = cx.within(sheet);
    effect(move || {
        let pressed = press.get();
        if open.get_untracked() && !pressed.is_some_and(&inside) {
            open.set(false);
        }
    });
}

impl View for SwipeRow {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let SwipeRow {
            content,
            start,
            end,
            start_label,
            end_label,
            backings,
        } = self;
        let row = cx.element();
        let content = content(cx);

        let edges = [
            (
                SwipeEdge::Start,
                start.is_some(),
                start_label,
                "Swipe start",
            ),
            (SwipeEdge::End, end.is_some(), end_label, "Swipe end"),
        ];
        let shared = Rc::new(Shared {
            swipe: RefCell::new(Swipe::new(start.is_some(), end.is_some())),
            x: signal(0.0),
            start: RefCell::new(start),
            end: RefCell::new(end),
        });

        let actions = edge_actions(cx, row, &shared, edges);
        let mut children = vec![content];
        if !actions.is_empty() {
            children.push(context_sheet(cx, row, content, &shared, actions));
        }
        cx.set_children(row, &children);

        let x = shared.x;
        cx.bind_transform(row, move || Transform::translate(x.get(), 0.0));
        // The row clips the content only while it is off its place: at rest nothing of it
        // lies outside, and the content's focus ring, just outside, is not cut.
        let moved = memo(move || x.get() != 0.0);
        cx.bind_visual(row, move || Visual::default().clip(moved.get()));

        let motion = swipe_motion(&shared);
        bind_drag(cx, row, &shared, motion);

        let scale = cx.env().scale;
        let sh = shared.clone();
        effect(move || sh.swipe.borrow_mut().set_scale(scale.get()));

        let frame = cx.frame_signal(row);
        effect(move || {
            let w = frame.get().w;
            shared.swipe.borrow_mut().set_width(w);
            shared.publish();
        });

        if backings.iter().all(Option::is_none) {
            return row;
        }
        backed(cx, row, x, backings)
    }
}

/// `row` in a box that paints the background under it: a canvas filling the box, drawn before the
/// row, outside the row's translation, so it stays put while the content moves. Returns the
/// box. The canvas is hidden from accessibility services: the row's actions name what a swipe
/// does.
fn backed(
    cx: &mut BuildCx,
    row: ElementId,
    x: Signal<f32>,
    backings: [Option<ColorRole>; 2],
) -> ElementId {
    let holder = cx.element();
    let env = cx.env();
    let scale = env.scale;
    let source = theme_source(cx);
    let backing = cx.canvas(fill_parent(), move |p| {
        let x = x.get();
        let role = if x < 0.0 {
            backings[SwipeEdge::Start.index()]
        } else if x > 0.0 {
            backings[SwipeEdge::End.index()]
        } else {
            None
        };
        let (w, h) = p.size();
        let Some((role, (left, width))) = role.zip(uncovered_strip(x, w, px_dp(scale.get())))
        else {
            return;
        };
        let color = source.get().colors.get(role);
        p.fill_rect(PaintRect::new(left, 0.0, width, h), [0.0; 4], color);
    });
    cx.bind_semantics(backing, || Semantics {
        hidden: true,
        ..Semantics::default()
    });
    cx.set_children(holder, &[backing, row]);
    holder
}

/// One physical pixel in dp at `scale` px per dp; 0 for a scale that is not a positive number.
fn px_dp(scale: f32) -> f32 {
    if scale > 0.0 && scale.is_finite() {
        1.0 / scale
    } else {
        0.0
    }
}

/// The part of a row `width` dp wide that content moved `x` dp sideways uncovers, as `(left,
/// width)` in dp, grown by `seam` dp under the content's edge and held to the row; `None` while
/// the content is at its place (or `x` is not finite).
///
/// The content's edge lands between pixels at a fractional x, where its antialiased fringe is
/// partly transparent: the background runs `seam` (one pixel) under it, so no sliver of what is
/// behind the row shows between the two. The content is opaque over that pixel except for the
/// fringe, so the overlap is not seen.
fn uncovered_strip(x: f32, width: f32, seam: f32) -> Option<(f32, f32)> {
    if x == 0.0 || !x.is_finite() || width.is_nan() || width <= 0.0 {
        return None;
    }
    if x > 0.0 {
        return Some((0.0, (x + seam).min(width)));
    }
    let left = (width + x - seam).max(0.0);
    Some((left, width - left))
}

/// An edge of a swipe row: the edge, whether it has a handler, its label, and the label used
/// without one.
type EdgeSpec = (SwipeEdge, bool, Option<Label>, &'static str);

/// The edges with a handler, each with its label, each also an accessibility action of `row`.
fn edge_actions(
    cx: &mut BuildCx,
    row: ElementId,
    shared: &Rc<Shared>,
    edges: [EdgeSpec; 2],
) -> Vec<(SwipeEdge, Rc<dyn Fn() -> String>)> {
    let mut actions: Vec<(SwipeEdge, Rc<dyn Fn() -> String>)> = Vec::new();
    for (edge, handled, label, fallback) in edges {
        if !handled {
            continue;
        }
        let label: Rc<dyn Fn() -> String> = match label {
            Some(label) => label,
            None => Rc::new(move || fallback.to_owned()),
        };
        let (sh, l) = (shared.clone(), label.clone());
        cx.accessibility_action(row, move || l(), move || sh.run(edge));
        actions.push((edge, label));
    }
    actions
}

/// The row's motion: steps the swipe each frame and runs a committed edge's handler.
fn swipe_motion(shared: &Rc<Shared>) -> Ticker {
    let sh = shared.clone();
    ticker(move |dt_ms| {
        let step = sh.swipe.borrow_mut().step(dt_ms);
        sh.publish();
        match step {
            Step::Moving => true,
            Step::Stopped => false,
            Step::Committed(edge) => {
                // A handler that removes the row's item disposes the row (and this ticker)
                // in the flush after it, before the next frame; a kept row springs back.
                let reset = ResetOnUnwind(&sh);
                sh.commit(edge);
                std::mem::forget(reset);
                true
            }
        }
    })
}

/// The row's touch: a press while it moves is the row's, and a horizontal drag moves it.
fn bind_drag(cx: &mut BuildCx, row: ElementId, shared: &Rc<Shared>, motion: Ticker) {
    let sh = shared.clone();
    cx.on_down(row, move || sh.swipe.borrow().busy());

    let sh = shared.clone();
    let fling = cx.env().fling;
    cx.on_pan(row, Axis::Horizontal, move |e: PanEvent| {
        // The content moves by a translation of the row's own dp, which is drawn `zoom` times as
        // long: the finger's distances on the screen are divided by it.
        let (dx, vx) = (e.dx / e.zoom, e.vx / e.zoom);
        let moving = {
            let mut swipe = sh.swipe.borrow_mut();
            match e.phase {
                PanPhase::Start => {
                    if swipe.drag_start(dx) {
                        // A grab stops the spring-back.
                        motion.stop();
                    }
                    return;
                }
                PanPhase::Update => {
                    swipe.drag_to(dx);
                    false
                }
                PanPhase::End => {
                    swipe.drag_to(dx);
                    swipe.release(vx, fling.get_untracked())
                }
                // `Cancel`, and a phase added later: the row springs back.
                _ => swipe.cancel(),
            }
        };
        if moving {
            motion.start();
        }
        sh.publish();
    });
}

#[cfg(test)]
mod tests;
