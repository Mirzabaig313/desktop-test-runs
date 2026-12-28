//! Swipe rows: a horizontal drag slides the content, and a long or fast one runs an action. The
//! slide is a paint transform and needs no layout.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    Axis, BackEvent, BuildCx, Direction, ElementId, FlingConfig, LayoutStyle, Offsets, PaintRect,
    PanEvent, PanPhase, Position, Semantics, Signal, SpringConfig, Ticker, Transform, View, Visual,
    effect, memo, signal, ticker,
};

use crate::TextValue;
use crate::button::{ButtonVariant, OnContainer, button};
use crate::containers::{fill_parent, hidden, raised_sheet};
use crate::look::theme_source;
use crate::scroll::{finite, rubber, unrubber};
use crate::settle::{RestFrame, SETTLE_PX, spring_toward, valid_scale};
use crate::theme::ColorRole;

/// A release past this share of the row's width commits.
const COMMIT_SHARE: f32 = 0.4;
/// In dp per second. A faster release towards an edge commits after [`MIN_FLING_TRAVEL`].
const COMMIT_SPEED: f32 = 1_000.0;
/// In dp.
const MIN_FLING_TRAVEL: f32 = 8.0;
/// How far the content follows towards an edge without a handler, as a share of the width.
const MAX_RESISTED: f32 = 0.15;
const SPRING: SpringConfig = SpringConfig::SNAPPY;

/// The side a row is swiped towards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SwipeEdge {
    /// To the left. The layout does not mirror for right-to-left text.
    Start,
    /// To the right.
    End,
}

impl SwipeEdge {
    /// The sign of the content's x.
    fn sign(self) -> f32 {
        match self {
            SwipeEdge::Start => -1.0,
            SwipeEdge::End => 1.0,
        }
    }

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
#[must_use]
pub struct SwipeRow {
    content: Box<dyn FnOnce(&mut BuildCx) -> ElementId>,
    start: Option<Handler>,
    end: Option<Handler>,
    start_label: Option<Label>,
    end_label: Option<Label>,
    /// The background for each edge, by [`SwipeEdge::index`].
    backings: [Option<ColorRole>; 2],
}

/// A row whose `content` slides sideways under a horizontal drag. Give it an action per edge with
/// [`SwipeRow::on_swipe`]. Towards an edge without one it only resists.
///
/// A release runs the action after 40 % of the row's width, or earlier when it is fast. The content
/// slides out first. If the action removes the row's item from a list with a
/// [key](crate::VirtualList::key), the row goes with it, and otherwise the content slides back in.
/// In a scroll view, a drag that starts up or down scrolls and does not swipe.
///
/// Screen readers get each action as a button on the row, named by [`SwipeRow::button_label`]. On
/// the keyboard the context-menu key opens a small sheet with the same actions while the focus is
/// in the row.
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
    /// Runs `f` when the row is swiped towards `edge`. There is one handler per edge: a later call
    /// replaces it.
    pub fn on_swipe(mut self, edge: SwipeEdge, f: impl FnMut() + 'static) -> Self {
        let f: Handler = Box::new(f);
        match edge {
            SwipeEdge::Start => self.start = Some(f),
            SwipeEdge::End => self.end = Some(f),
        }
        self
    }

    /// The name of `edge`'s action for screen readers and in the keyboard's sheet, such as
    /// "Archive". "Swipe start" or "Swipe end" by default.
    pub fn button_label(mut self, edge: SwipeEdge, label: impl Into<TextValue>) -> Self {
        let label: Label = label.into().into_reader();
        match edge {
            SwipeEdge::Start => self.start_label = Some(label),
            SwipeEdge::End => self.end_label = Some(label),
        }
        self
    }

    /// The colour behind the content while it is moved towards `edge`, such as red for a delete
    /// action. It assumes that the content fills the row.
    pub fn background(mut self, edge: SwipeEdge, role: ColorRole) -> Self {
        self.backings[edge.index()] = Some(role);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    Idle,
    /// Without resistance the content is at `from + (finger - at)`. `at` is the finger's x when the
    /// drag began.
    Dragging {
        from: f32,
        at: f32,
    },
    /// To 0.
    Returning,
    Committing {
        edge: SwipeEdge,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Moving,
    Stopped,
    /// Slid out. The handler runs now, and the content springs back unless the row goes.
    Committed(SwipeEdge),
}

/// The swipe physics, without signals.
#[derive(Debug)]
struct Swipe {
    /// In dp.
    x: f32,
    /// In dp per second.
    v: f32,
    /// 0 before the layout. Nothing commits then.
    width: f32,
    start: bool,
    end: bool,
    motion: Motion,
    /// Physical pixels per dp.
    scale: f32,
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

    fn set_scale(&mut self, scale: f32) {
        self.scale = valid_scale(scale);
    }

    fn swipeable(&self, sign: f32) -> bool {
        if sign < 0.0 { self.start } else { self.end }
    }

    fn cap(&self) -> f32 {
        self.width * MAX_RESISTED
    }

    /// The x shown for an unresisted `raw`.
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

    /// The inverse of [`Swipe::band`].
    fn unband(&self, x: f32) -> f32 {
        let sign = x.signum();
        if x == 0.0 || self.swipeable(sign) {
            x
        } else {
            sign * unrubber(x.abs(), self.cap())
        }
    }

    /// Whether the content moves or is held. Taps on it are swallowed then.
    fn busy(&self) -> bool {
        !matches!(self.motion, Motion::Idle)
    }

    /// A drag began with the finger at `at`. It grabs the content where it is, but not while it
    /// slides out. Returns whether the drag is followed.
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

    fn drag_to(&mut self, at: f32) {
        if !at.is_finite() {
            return;
        }
        if let Motion::Dragging { from, at: start } = self.motion {
            self.x = self.band(from + (at - start));
        }
    }

    /// The finger lifted at `vx` dp/s. Returns whether the content moves on. `fling` is checked
    /// here, as an app can write bad limits into `Env::fling`.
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

    /// Returns whether the content moves back.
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
        // Out, without waiting for the invisible end of the spring.
        if let Motion::Committing { edge } = self.motion
            && (self.x - target) * edge.sign() * self.scale >= -SETTLE_PX
        {
            // From here it springs back in if the row stays.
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

    /// A row that slides out goes on to the new edge.
    fn set_width(&mut self, w: f32) {
        self.width = finite(w).max(0.0);
        if matches!(self.motion, Motion::Dragging { .. } | Motion::Idle) {
            self.x = self.band(self.unband(self.x));
        }
    }
}

/// Shared by the row's handlers, effect and ticker.
struct Shared {
    swipe: RefCell<Swipe>,
    /// As painted.
    x: Signal<f32>,
    start: RefCell<Option<Handler>>,
    end: RefCell<Option<Handler>>,
}

impl Shared {
    fn publish(&self) {
        // A handler may have disposed of the row and its signal.
        let Some(shown) = self.x.try_get_untracked() else {
            return;
        };
        let x = self.swipe.borrow().x;
        if shown.to_bits() != x.to_bits() {
            self.x.set(x);
        }
    }

    /// Runs `edge`'s action without a slide. Not while the row slides out, which would run it
    /// twice.
    fn run(&self, edge: SwipeEdge) {
        let committing = matches!(self.swipe.borrow().motion, Motion::Committing { .. });
        if !committing {
            self.commit(edge);
        }
    }

    /// Do not hold a borrow of the swipe.
    fn commit(&self, edge: SwipeEdge) {
        let slot = match edge {
            SwipeEdge::Start => &self.start,
            SwipeEdge::End => &self.end,
        };
        // Taken out while it runs, as it may drop the row. Put back afterwards, also on a panic.
        let mut lent = Lent {
            slot,
            handler: slot.borrow_mut().take(),
        };
        if let Some(h) = lent.handler.as_mut() {
            h();
        }
    }
}

/// Puts the content back when a handler panics. The panic stops the ticker, and the row would stay
/// out at the edge.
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

/// Puts the handler back into its slot on drop.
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

/// The sheet with the row's actions as buttons, opened by the context-menu key. A child of `row`.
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

/// The sheet's box over the row's end. It is nothing while closed.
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
    // No empty group in the tree for every row.
    cx.bind_semantics(sheet, move || Semantics {
        hidden: !open.get(),
        ..Semantics::default()
    });
    cx.bind_visual(sheet, move || {
        if !open.get() {
            return Visual::default();
        }
        raised_sheet(source)
    });
    sheet
}

/// The sheet's buttons, built while it is open. The first one gets the focus and holds the Back
/// handler. The focus goes back to `content` when the sheet closes.
fn sheet_buttons(
    cx: &mut BuildCx,
    sheet: ElementId,
    open: Signal<bool>,
    (focus, content): (Signal<Option<ElementId>>, ElementId),
    shared: &Rc<Shared>,
    actions: Vec<(SwipeEdge, Rc<dyn Fn() -> String>)>,
) {
    // With `restore`, the focus goes back to the content.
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
                        // First, as the action may remove the row.
                        close(true);
                        sh.run(edge);
                    })
                    .build(cx)
            })
            .collect();
        let first = buttons[0];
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

/// Closes the sheet when the focus or a press goes elsewhere.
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
        // Only while the content is moved. At rest the clip would cut the focus ring around it.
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

/// Puts `row` in a box with a canvas under it that paints the background. The canvas is outside the
/// row's transform and stays in place.
fn backed(
    cx: &mut BuildCx,
    row: ElementId,
    x: Signal<f32>,
    backings: [Option<ColorRole>; 2],
) -> ElementId {
    let holder = cx.element();
    let scale = cx.env().scale;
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
    cx.bind_semantics(backing, hidden);
    cx.set_children(holder, &[backing, row]);
    holder
}

/// One physical pixel in dp, or 0 for a scale that is not positive.
fn px_dp(scale: f32) -> f32 {
    if scale > 0.0 && scale.is_finite() {
        1.0 / scale
    } else {
        0.0
    }
}

/// The part of the row that the moved content uncovers, as left edge and width in dp, or `None` at
/// rest.
///
/// It reaches `seam` dp under the content. At a fractional x the content's edge is antialiased, and
/// what is behind the row would show through.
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

/// An edge, whether it has a handler, its label and the label used without one.
type EdgeSpec = (SwipeEdge, bool, Option<Label>, &'static str);

/// The edges with a handler and their labels. Each is also an accessibility action of `row`.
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

/// Steps the swipe and runs the handler of an edge it reached.
fn swipe_motion(shared: &Rc<Shared>) -> Ticker {
    let sh = shared.clone();
    ticker(move |dt_ms| {
        let step = sh.swipe.borrow_mut().step(dt_ms);
        sh.publish();
        match step {
            Step::Moving => true,
            Step::Stopped => false,
            Step::Committed(edge) => {
                // A handler that removes the row's item disposes of the row and this ticker in the
                // next flush. A row that stays springs back.
                let reset = ResetOnUnwind(&sh);
                sh.commit(edge);
                std::mem::forget(reset);
                true
            }
        }
    })
}

/// A press on a moving row is swallowed.
fn bind_drag(cx: &mut BuildCx, row: ElementId, shared: &Rc<Shared>, motion: Ticker) {
    let sh = shared.clone();
    cx.on_down(row, move || sh.swipe.borrow().busy());

    let sh = shared.clone();
    let fling = cx.env().fling;
    cx.on_pan(row, Axis::Horizontal, move |e: PanEvent| {
        // The content moves in the row's own dp, and the finger in screen dp.
        let (dx, vx) = (e.dx / e.zoom, e.vx / e.zoom);
        let moving = {
            let mut swipe = sh.swipe.borrow_mut();
            match e.phase {
                PanPhase::Start => {
                    if swipe.drag_start(dx) {
                        // A grab stops the spring.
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
                // `Cancel` and any later phase let the row spring back.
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
