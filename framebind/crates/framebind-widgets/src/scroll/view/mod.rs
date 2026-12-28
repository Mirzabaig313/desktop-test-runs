//! The scroll view's elements, and the handlers and effects that feed the physics ([`Scroll`]).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use framebind_core::{
    Axis, AxisScroll, BuildCx, Direction, Edges, ElementId, FlingAxis, FlingConfig, FlingSample,
    HostFling, LayoutFrame, LayoutStyle, PanEvent, PanPhase, Role, ScrollStep, Semantics, Signal,
    Ticker, Transform, View, Visual, effect, host_fling, reveal_focus_again, signal, ticker,
    untrack,
};

use super::bar::{self, BarView};
use super::handle::ScrollHandle;
use super::phase::{PhaseListener, PhaseReport};
use super::physics::{LastMove, Scroll};
use super::{BuildSemantics, Inset, RowCall, ScrollBar, ScrollView, Size, finite};
use crate::focus_ring::focus_ring;
use crate::look::theme_source;
use crate::refresh::Pull;

/// Shared by the view's handlers, effects and ticker.
struct Shared {
    scroll: RefCell<Scroll>,
    /// The offset bound with [`ScrollView::offset`], or one of the view's own. The app may dispose
    /// of it first.
    signal: Signal<f32>,
    /// The offset that is painted. The view's own.
    shown: Signal<f32>,
    /// What the view last wrote to `signal`.
    written: Cell<f32>,
    /// Whether the view wrote `signal` since the jump effect last ran, which then ignores that
    /// write.
    own_write: Cell<bool>,
    /// The focused element for which a reveal was refused during a drag. The release asks for it
    /// again with [`reveal_focus_again`], since the place may have changed by then.
    refused: Cell<Option<Option<ElementId>>>,
    /// The fling that the host runs, under `FlingCurve::Host`.
    host: HostFling,
    axis: FlingAxis,
    /// `Env::fling`, read at each release.
    env_fling: Signal<FlingConfig>,
    phase: PhaseReport,
    pull: Option<Rc<Pull>>,
}

impl Shared {
    fn new(
        offset: Option<Signal<f32>>,
        horizontal: bool,
        env_fling: Signal<FlingConfig>,
        on_phase: Option<PhaseListener>,
        pull: Option<Rc<Pull>>,
    ) -> Shared {
        let s = offset.unwrap_or_else(|| signal(0.0));
        let start = s.try_get_untracked().unwrap_or(0.0);
        let mut scroll = Scroll::new(start);
        if pull.is_some() {
            scroll.hold_pulls();
        }
        // The sanitised start. The jump effect's first run writes it over a value that was refused.
        Shared {
            written: Cell::new(scroll.offset),
            shown: signal(scroll.offset),
            scroll: RefCell::new(scroll),
            signal: s,
            own_write: Cell::new(false),
            refused: Cell::new(None),
            host: host_fling(),
            axis: if horizontal {
                FlingAxis::Horizontal
            } else {
                FlingAxis::Vertical
            },
            env_fling,
            phase: PhaseReport::new(on_phase),
            pull,
        }
    }

    /// Writes the offset to the signals if it changed. Do not hold a borrow.
    fn publish(&self) {
        let offset = self.scroll.borrow().offset;
        if self.written.get().to_bits() != offset.to_bits() {
            self.write(offset);
        }
    }

    /// Reports a changed phase to the app's listener and the pull to the refresh. Everything that
    /// changes the scroll calls this last, except a correction ([`ScrollHook::correct`]), which
    /// keeps the phase. Do not hold a borrow.
    fn tell_phase(&self) {
        self.phase.tell(|| self.scroll.borrow().phase());
        if let Some(pull) = &self.pull {
            let pulled = self.scroll.borrow().pull();
            pull.follow(pulled);
        }
    }

    /// A pull that is far enough asks for a refresh. Call it before the release, which ends the
    /// pull, and not for a cancelled gesture.
    fn let_go_of_pull(&self) {
        if let Some(pull) = &self.pull {
            let pulled = self.scroll.borrow().pull();
            pull.let_go(pulled);
        }
    }

    fn write(&self, value: f32) {
        self.written.set(value);
        // The app may have disposed of its signal first.
        if self.signal.try_set(value).is_some() {
            self.own_write.set(true);
        }
        self.show(value);
    }

    fn show(&self, value: f32) {
        if self.shown.get_untracked().to_bits() != value.to_bits() {
            self.shown.set(value);
        }
    }

    /// Changes the scroll and stops the host's fling if the content no longer follows it. Every
    /// change but a correction goes through here.
    fn change<R>(&self, apply: impl FnOnce(&mut Scroll) -> R) -> R {
        let result = apply(&mut self.scroll.borrow_mut());
        if !self.scroll.borrow().gliding() && self.host.is_running() {
            self.host.stop();
        }
        result
    }

    /// Whether the app wrote the offset and the jump effect has yet to run. The view must not write
    /// over it.
    fn jump_waits(&self) -> bool {
        self.signal
            .try_get_untracked()
            .is_some_and(|asked| asked.to_bits() != self.written.get().to_bits())
    }

    fn start_host(&self, speed: f32) -> bool {
        self.host.start(speed, self.axis)
    }

    /// The host's latest report, if the content follows its fling.
    fn glide_report(&self) -> Option<FlingSample> {
        if self.scroll.borrow().gliding() {
            self.host.sample()
        } else {
            None
        }
    }
}

fn along(horizontal: bool, x: f32, y: f32) -> f32 {
    if horizontal { x } else { y }
}

fn main_size(horizontal: bool, f: LayoutFrame) -> f32 {
    along(horizontal, f.w, f.h)
}

impl View for ScrollView {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let horizontal = self.horizontal;
        let viewport = cx.element();
        let content = cx.element();
        // Here, where a `bars_inset` around the view is found.
        let inset = self.inset.resolve();
        let refresh = self.refresh.filter(|_| !horizontal);
        let pull = refresh.map(|refresh| Pull::new(cx, refresh));
        let shared = Rc::new(Shared::new(
            self.offset,
            horizontal,
            cx.env().fling,
            self.on_phase,
            pull.clone(),
        ));
        let kids = crate::overlay_warnings::building_scroll_content(|| {
            (self.content)(cx, viewport, shared.shown)
        });
        let fling = step_each_frame(&shared);
        let control = Rc::new(Control {
            shared: shared.clone(),
            fling,
            reduce_motion: cx.env().reduce_motion,
            row_call: None,
        });
        let bar_view = BarView {
            viewport,
            content,
            shown: shared.shown,
            horizontal,
            control,
            inset,
        };
        lay_out(
            cx,
            (viewport, content),
            (self.size, inset),
            horizontal,
            self.scroll_bar,
        );
        // Last, so it paints over the content.
        put_in_content(cx, content, kids, self.scroll_bar, bar_view);
        if let Some(pull) = pull {
            pull.offer_action(cx, viewport);
            let indicator = pull.build_indicator(cx, (viewport, content), shared.shown, inset);
            // After the content, so it paints over it.
            cx.set_children(viewport, &[content, indicator]);
        }
        dress_viewport(cx, viewport, self.semantics);
        bind_handle(cx, self.handle, &shared, fling, self.row_call);
        if let Some(hook) = self.scroll_hook {
            hook.bind(&shared);
        }
        paint_at_offset(cx, viewport, shared.shown, horizontal);
        hold_on_touch(cx, viewport, &shared, fling);
        drag_on_pan(cx, viewport, &shared, fling, horizontal);
        scroll_on_input(cx, viewport, &shared, fling, horizontal);
        reveal_on_ask(cx, viewport, &shared, fling);
        page_on_ask(cx, viewport, &shared, fling);
        follow_sizes(
            cx,
            (viewport, content),
            (&shared, inset, self.cover),
            fling,
            horizontal,
        );
        follow_scale(cx, &shared);
        jump_on_outside_writes(shared, fling);
        viewport
    }
}

/// Lays out the viewport and the content. The content is padded by the inset along the axis, and
/// leaves room for a scroll bar that stays.
fn lay_out(
    cx: &mut BuildCx,
    (viewport, content): (ElementId, ElementId),
    (size, inset): (Size, Inset),
    horizontal: bool,
    choice: ScrollBar,
) {
    let direction = if horizontal {
        Direction::Row
    } else {
        Direction::Column
    };
    cx.set_children(viewport, &[content]);
    cx.bind_layout(viewport, move || size.layout(direction));
    let (source, density) = (theme_source(cx), cx.env().density);
    cx.bind_layout(content, move || {
        let gutter = if choice == ScrollBar::Never {
            0.0
        } else {
            bar::lasting_width(choice, density.get(), source)
        };
        let room = inset.get();
        let padding = if horizontal {
            Edges {
                bottom: gutter,
                start: room.start(),
                end: room.end(),
                ..Edges::default()
            }
        } else {
            Edges {
                end: gutter,
                top: room.start(),
                bottom: room.end(),
                ..Edges::default()
            }
        };
        LayoutStyle {
            direction,
            shrink: 0.0,
            padding,
            ..LayoutStyle::default()
        }
    });
}

/// With [`ScrollBar::Look`] a change of the density builds or drops the bar, and `kids` stay as
/// they are.
fn put_in_content(
    cx: &mut BuildCx,
    content: ElementId,
    mut kids: Vec<ElementId>,
    choice: ScrollBar,
    view: BarView,
) {
    match choice {
        ScrollBar::Never => cx.set_children(content, &kids),
        ScrollBar::Always => {
            kids.push(bar::build(cx, choice, view));
            cx.set_children(content, &kids);
        }
        _ => {
            let density = cx.env().density;
            cx.bind_children(content, move |cx| {
                let mut children = kids.clone();
                if bar::can_show(choice, density.get()) {
                    children.push(bar::build(cx, choice, view.clone()));
                }
                children
            });
        }
    }
}

fn dress_viewport(cx: &mut BuildCx, viewport: ElementId, semantics: Option<BuildSemantics>) {
    // The view takes the keyboard focus itself while no control shows in it.
    let source = theme_source(cx);
    cx.bind_visual(viewport, move || {
        let theme = source.get();
        focus_ring(
            Visual::default().clip(true),
            &theme,
            theme.colors.background,
        )
    });
    cx.set_scrollable(viewport, true);
    match semantics {
        Some(f) => cx.bind_semantics(viewport, f),
        None => cx.bind_semantics(viewport, || Semantics {
            role: Role::ScrollView,
            ..Semantics::default()
        }),
    }
}

/// Moves the content on each frame while it moves by itself.
fn step_each_frame(shared: &Rc<Shared>) -> Ticker {
    let sh = shared.clone();
    ticker(move |dt_ms| {
        let report = sh.glide_report();
        // Read after the listener has run, which may have started an animated scroll or stopped the
        // motion.
        sh.change(|scroll| scroll.advance(dt_ms, report, &mut |speed| sh.start_host(speed)));
        sh.publish();
        sh.tell_phase();
        sh.scroll.borrow().moves_by_itself()
    })
}

/// What a [`ScrollHandle`] reaches of its view.
pub(crate) struct Control {
    shared: Rc<Shared>,
    fling: Ticker,
    reduce_motion: Signal<bool>,
    row_call: Option<RowCall>,
}

impl Control {
    /// The view's own signals live as long as it does.
    pub(crate) fn is_alive(&self) -> bool {
        self.shared.shown.is_alive()
    }

    pub(crate) fn jump_to(&self, dp: f32) {
        self.jump(dp, false);
    }

    /// Jumps to a list's row, whose offset is `top`, and keeps the view on it
    /// (`Scroll::bring_row`).
    pub(crate) fn jump_to_row(&self, top: f32) {
        self.jump(top, true);
    }

    fn jump(&self, dp: f32, to_row: bool) {
        let jumped = jump(&self.shared, self.fling, dp);
        if jumped && to_row {
            self.shared.scroll.borrow_mut().bring_row();
        }
        self.shared.publish();
        self.shared.tell_phase();
    }

    /// Springs the content to `dp`, or jumps with `Env::reduce_motion`.
    pub(crate) fn animate_to(&self, dp: f32) {
        self.animate(dp, false);
    }

    /// Springs to a list's row, whose offset is `top`, and keeps the view on it.
    pub(crate) fn animate_to_row(&self, top: f32) {
        self.animate(top, true);
    }

    fn animate(&self, dp: f32, to_row: bool) {
        // Refused before anything stops.
        if !dp.is_finite() {
            return;
        }
        if self.reduce_motion.try_get_untracked().unwrap_or(false) {
            return self.jump(dp, to_row);
        }
        let sh = &self.shared;
        let moving = sh.change(|scroll| scroll.animate_to(dp));
        if to_row {
            sh.scroll.borrow_mut().bring_row();
        }
        if moving {
            // A reveal that was refused during the drag must not undo this.
            sh.refused.set(None);
            self.fling.start();
        } else {
            self.fling.stop();
        }
        sh.publish();
        sh.tell_phase();
    }

    /// The offset for row `index`, or `None` without rows. The list takes this as the call itself
    /// (see [`RowCall`]), so ask only right before the view goes there. Untracked.
    pub(crate) fn call_row(&self, index: usize) -> Option<f32> {
        let row_call = self.row_call.as_ref()?;
        untrack(|| row_call(index))
    }

    /// Returns whether the content moved.
    pub(crate) fn page(&self, step: ScrollStep) -> bool {
        page(&self.shared, self.fling, step)
    }
}

fn bind_handle(
    cx: &mut BuildCx,
    handle: Option<ScrollHandle>,
    shared: &Rc<Shared>,
    fling: Ticker,
    row_call: Option<RowCall>,
) {
    let Some(handle) = handle else {
        return;
    };
    handle.bind(Rc::new(Control {
        shared: shared.clone(),
        fling,
        reduce_motion: cx.env().reduce_motion,
        row_call,
    }));
}

/// Lets a measured list read its view's position and correct it. The list makes it, and the view
/// binds it when it is built. Before that, and after the view is gone, it does nothing.
#[derive(Clone, Default)]
pub(crate) struct ScrollHook(Rc<RefCell<Weak<Shared>>>);

impl ScrollHook {
    fn bind(&self, shared: &Rc<Shared>) {
        *self.0.borrow_mut() = Rc::downgrade(shared);
    }

    fn read<R>(&self, read: impl FnOnce(&Scroll) -> R) -> Option<R> {
        let shared = self.0.borrow().upgrade()?;
        let scroll = shared.scroll.borrow();
        Some(read(&scroll))
    }

    /// In dp.
    pub(crate) fn offset(&self) -> Option<f32> {
        self.read(|scroll| scroll.offset)
    }

    /// In dp.
    pub(crate) fn viewport(&self) -> f32 {
        self.read(Scroll::viewport).unwrap_or(0.0)
    }

    pub(crate) fn last_move(&self) -> LastMove {
        self.read(Scroll::last_move).unwrap_or(LastMove::Other)
    }

    pub(crate) fn moves_by_itself(&self) -> bool {
        self.read(Scroll::moves_by_itself).unwrap_or(false)
    }

    /// Moves the view by `by_dp` for content that is now `content_dp` long (see `Scroll::correct`).
    /// No motion stops and no phase is reported. Does nothing while a jump of the app waits. Do not
    /// hold a borrow of the view.
    pub(crate) fn correct(&self, by_dp: f32, content_dp: f32, row_top_dp: Option<f32>) {
        let Some(shared) = self.0.borrow().upgrade() else {
            return;
        };
        if shared.jump_waits() {
            return;
        }
        shared
            .scroll
            .borrow_mut()
            .correct(by_dp, content_dp, row_top_dp);
        shared.publish();
    }
}

fn paint_at_offset(cx: &mut BuildCx, viewport: ElementId, shown: Signal<f32>, horizontal: bool) {
    cx.bind_transform(viewport, move || {
        let o = finite(shown.get());
        if horizontal {
            Transform::translate(-o, 0.0)
        } else {
            Transform::translate(0.0, -o)
        }
    });
}

/// A touch stops a moving content and holds it. When the finger lifts without a drag, or another
/// view takes the touch, the hold ends as a release at rest.
fn hold_on_touch(cx: &mut BuildCx, viewport: ElementId, shared: &Rc<Shared>, fling: Ticker) {
    let focus = cx.env().focus;
    let (sh, lifted) = (shared.clone(), shared.clone());
    cx.on_down_and_end(
        viewport,
        move || {
            let swallow = sh.change(Scroll::down);
            fling.stop();
            sh.tell_phase();
            swallow
        },
        move || {
            // Something else may have ended the hold and moved the content since. The release then
            // changes nothing.
            if release(&lifted, 0.0, focus) {
                fling.start();
            } else {
                fling.stop();
            }
            lifted.publish();
            lifted.tell_phase();
        },
    );
}

fn drag_on_pan(
    cx: &mut BuildCx,
    viewport: ElementId,
    shared: &Rc<Shared>,
    fling: Ticker,
    horizontal: bool,
) {
    let axis = if horizontal {
        Axis::Horizontal
    } else {
        Axis::Vertical
    };
    let focus = cx.env().focus;
    let sh = shared.clone();
    cx.on_pan(viewport, axis, move |e: PanEvent| {
        let moving = apply_pan(&sh, e, horizontal, focus);
        if moving {
            fling.start();
        } else {
            fling.stop();
        }
        sh.publish();
        sh.tell_phase();
    });
}

/// Returns whether the content moves on by itself.
fn apply_pan(sh: &Shared, e: PanEvent, horizontal: bool, focus: Signal<Option<ElementId>>) -> bool {
    // The content is drawn `zoom` times as large, and the finger's distances are in screen dp.
    let at = along(horizontal, e.dx, e.dy) / e.zoom;
    match e.phase {
        PanPhase::Start => {
            sh.change(|scroll| scroll.drag_start(at));
            false
        }
        PanPhase::Update => {
            sh.change(|scroll| scroll.drag_to(at));
            false
        }
        PanPhase::End => {
            sh.change(|scroll| scroll.drag_to(at));
            sh.let_go_of_pull();
            release(sh, along(horizontal, e.vx, e.vy) / e.zoom, focus)
        }
        // `Cancel` and any later phase are a release at rest.
        _ => release(sh, 0.0, focus),
    }
}

/// The finger lifted, or a trackpad scroll ended. Returns whether the content moves on by itself. A
/// reveal that was refused earlier counts only if the drag was still running: a jump or a page
/// ended it on purpose.
fn release(sh: &Shared, finger_v: f32, focus: Signal<Option<ElementId>>) -> bool {
    let (was_dragging, moving) = sh.change(|scroll| {
        let was_dragging = scroll.dragging();
        let mut start_host = |speed| sh.start_host(speed);
        let moving = scroll.release_with(finger_v, sh.env_fling.get_untracked(), &mut start_host);
        (was_dragging, moving)
    });
    ask_refused_reveal_again(sh, was_dragging, focus);
    moving
}

/// A wheel step moves the content at once. A trackpad scroll is a drag without a finger. What the
/// view cannot use goes to the view around it.
fn scroll_on_input(
    cx: &mut BuildCx,
    viewport: ElementId,
    shared: &Rc<Shared>,
    fling: Ticker,
    horizontal: bool,
) {
    let axis = if horizontal {
        Axis::Horizontal
    } else {
        Axis::Vertical
    };
    let focus = cx.env().focus;
    let sh = shared.clone();
    cx.on_scroll_input(viewport, axis, move |input| {
        let took = apply_scroll(&sh, input, focus, fling);
        sh.publish();
        sh.tell_phase();
        took
    });
}

/// Returns whether the view takes the input. Updates and ends come only after a begin that it took.
fn apply_scroll(
    sh: &Shared,
    input: AxisScroll,
    focus: Signal<Option<ElementId>>,
    fling: Ticker,
) -> bool {
    match input {
        AxisScroll::Step { delta_dp } => {
            let moved = sh.change(|scroll| scroll.wheel_step(delta_dp));
            if moved {
                // A reveal that was refused before must not undo this.
                sh.refused.set(None);
                fling.stop();
            }
            moved
        }
        AxisScroll::Begin { delta_dp } => {
            let takes = sh.change(|scroll| {
                let takes = scroll.takes_begin(delta_dp);
                if takes {
                    scroll.drag_start(0.0);
                }
                takes
            });
            if takes {
                fling.stop();
            }
            takes
        }
        AxisScroll::Update { delta_dp } => {
            sh.change(|scroll| scroll.drag_by(delta_dp));
            true
        }
        AxisScroll::End { velocity_dp } => {
            sh.let_go_of_pull();
            if release(sh, velocity_dp, focus) {
                fling.start();
            } else {
                fling.stop();
            }
            true
        }
        // A kind added later goes to the view around.
        _ => false,
    }
}

/// Asks again for a reveal that was refused during the drag, if the same element still has the
/// focus.
fn ask_refused_reveal_again(sh: &Shared, was_dragging: bool, focus: Signal<Option<ElementId>>) {
    let again = sh
        .refused
        .take()
        .is_some_and(|asked| was_dragging && asked.is_some() && asked == focus.get_untracked());
    if again {
        reveal_focus_again();
    }
}

/// Keeps a focused field's caret in view. During a drag it waits for the release.
fn reveal_on_ask(cx: &mut BuildCx, viewport: ElementId, shared: &Rc<Shared>, fling: Ticker) {
    let focus = cx.env().focus;
    let sh = shared.clone();
    cx.on_reveal(viewport, move |top, bottom| {
        let jumped = sh.change(|scroll| {
            if scroll.dragging() {
                sh.refused.set(Some(focus.get_untracked()));
                false
            } else {
                sh.refused.set(None);
                scroll.reveal(top, bottom)
            }
        });
        if jumped {
            fling.stop();
            sh.publish();
        }
        sh.tell_phase();
    });
}

fn page_on_ask(cx: &mut BuildCx, viewport: ElementId, shared: &Rc<Shared>, fling: Ticker) {
    let sh = shared.clone();
    cx.on_scroll_page(viewport, move |step| page(&sh, fling, step));
}

/// Returns whether the content moved.
fn page(sh: &Shared, fling: Ticker, step: ScrollStep) -> bool {
    let moved = sh.change(|scroll| scroll.page(step));
    if moved {
        // A reveal that was refused before must not undo this.
        sh.refused.set(None);
        fling.stop();
        sh.publish();
    }
    sh.tell_phase();
    moved
}

/// Passes the sizes and the insets to the physics and the scroll position to screen readers.
fn follow_sizes(
    cx: &mut BuildCx,
    (viewport, content): (ElementId, ElementId),
    (shared, inset, cover): (&Rc<Shared>, Inset, Option<Signal<f32>>),
    fling: Ticker,
    horizontal: bool,
) {
    let covered = move || cover.map_or(0.0, |cover| cover.get());
    let (viewport_frame, content_frame) = (cx.frame_signal(viewport), cx.frame_signal(content));
    let shown = shared.shown;
    cx.bind_scroll_position(viewport, move || {
        let max = main_size(horizontal, content_frame.get())
            - main_size(horizontal, viewport_frame.get());
        (shown.get(), max.max(0.0))
    });
    if inset.is_set() || cover.is_some() {
        // For the keys, a row under a bar is not in view.
        cx.bind_content_inset(viewport, move || {
            let room = inset.get();
            (room.start() + covered(), room.end())
        });
    }
    let sh = shared.clone();
    effect(move || {
        let (v, c) = (viewport_frame.get(), content_frame.get());
        let room = inset.get();
        sh.scroll
            .borrow_mut()
            .set_insets(room.start() + covered(), room.end());
        let stopped = sh
            .change(|scroll| scroll.set_sizes(main_size(horizontal, v), main_size(horizontal, c)));
        if stopped {
            fling.stop();
        }
        sh.publish();
        sh.tell_phase();
    });
}

fn follow_scale(cx: &mut BuildCx, shared: &Rc<Shared>) {
    let scale = cx.env().scale;
    let sh = shared.clone();
    effect(move || sh.scroll.borrow_mut().set_scale(scale.get()));
}

/// Returns whether it jumped: not to a value that is not finite.
fn jump(shared: &Shared, fling: Ticker, to: f32) -> bool {
    let jumped = shared.change(|scroll| scroll.jump(to));
    if jumped {
        // A reveal that was refused before must not undo this.
        shared.refused.set(None);
        fling.stop();
    }
    jumped
}

/// Any write to the offset signal that is not the view's own is a jump.
fn jump_on_outside_writes(shared: Rc<Shared>, fling: Ticker) {
    let s = shared.signal;
    effect(move || {
        // The app may dispose of its signal before the view.
        let Some(to) = s.try_get() else {
            return;
        };
        if shared.own_write.replace(false) && to.to_bits() == shared.written.get().to_bits() {
            return;
        }
        jump(&shared, fling, to);
        let now = shared.scroll.borrow().offset;
        if now.to_bits() == to.to_bits() {
            shared.written.set(now);
            shared.show(now);
        } else {
            // Clamped or refused.
            shared.write(now);
        }
        shared.tell_phase();
    });
}

// Its fake host also serves `scroll/tests/shift.rs`.
#[cfg(test)]
pub(super) mod tests;
