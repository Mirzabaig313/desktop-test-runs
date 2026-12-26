//! The scroll view's element: the viewport and its content, the handlers and effects that feed
//! the physics ([`Scroll`]), the offset signals they write, and the fling the host runs for it.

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

/// The scroll state shared by the view's handlers, effects and ticker, and the offset signals.
struct Shared {
    scroll: RefCell<Scroll>,
    /// The offset bound with [`ScrollView::offset`] (or one of the view's own). The app may
    /// dispose it first: every use checks it is alive.
    signal: Signal<f32>,
    /// The offset shown: what the transform paints. The view's own, so it lives as long as
    /// the view does.
    shown: Signal<f32>,
    /// The value last written to `signal` by the view.
    written: Cell<f32>,
    /// The view wrote `signal` since its jump effect last ran: a run that sees `written` is
    /// the view's own write, not a jump.
    own_write: Cell<bool>,
    /// A reveal was asked for while the user dragged, with the focused element then: the
    /// release asks the app to reveal it again (see [`reveal_focus_again`]), for wherever it
    /// is by then, rather than replay a rect that the drag (or a layout change) made stale.
    refused: Cell<Option<Option<ElementId>>>,
    /// The fling the host runs for the view, under `FlingCurve::Host`; the content follows it
    /// while it glides.
    host: HostFling,
    /// The axis the host flings along: the view's.
    axis: FlingAxis,
    /// `Env::fling`, read at each release.
    env_fling: Signal<FlingConfig>,
    /// The phase told to the app's listener, if it set one.
    phase: PhaseReport,
    /// The pull to refresh, when the view has one ([`ScrollView::refresh`]).
    pull: Option<Rc<Pull>>,
}

impl Shared {
    /// The state of a view bound to `offset` (or to an offset signal of its own), at the
    /// offset it holds now, flinging along its axis under `env_fling` (`Env::fling`), telling
    /// its phase to `on_phase` and its pulls to `pull`.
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
        // The sanitised start: the jump effect's first run writes it back over a start the
        // scroll refused (NaN, negative).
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

    /// Writes the current offset to the signals when it changed. Call with no borrow held.
    fn publish(&self) {
        let offset = self.scroll.borrow().offset;
        if self.written.get().to_bits() != offset.to_bits() {
            self.write(offset);
        }
    }

    /// Tells the app's listener the scroll's phase when it changed. Every handler, effect and
    /// frame that changes the scroll calls it last, after its fling start or stop and its
    /// `publish`; a correction ([`ScrollHook::correct`]) does not, since it keeps the phase. Call
    /// with no borrow held. The refresh hears the pull here too, so no path that ends a drag can
    /// leave its indicator behind.
    fn tell_phase(&self) {
        self.phase.tell(|| self.scroll.borrow().phase());
        if let Some(pull) = &self.pull {
            let pulled = self.scroll.borrow().pull();
            pull.follow(pulled);
        }
    }

    /// The finger lifts, or a trackpad scroll ends, with the content where the last move left it:
    /// a pull that is far enough asks for a refresh. Call before the release, which ends the
    /// pull; a gesture taken away (a cancel) does not come here.
    fn let_go_of_pull(&self) {
        if let Some(pull) = &self.pull {
            let pulled = self.scroll.borrow().pull();
            pull.let_go(pulled);
        }
    }

    fn write(&self, value: f32) {
        self.written.set(value);
        // The app may have disposed its signal first: the view scrolls on without it.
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

    /// Changes the scroll with `apply`, then stops the host's fling unless the content still
    /// glides on it. Every change of the scroll but a correction goes through here, so a touch, a
    /// jump, a page, a reveal, a resize out of range and an edge all stop it, and no path can
    /// forget to. A correction ([`ScrollHook::correct`]) keeps the motion, a glide included, so it
    /// has nothing to stop.
    fn change<R>(&self, apply: impl FnOnce(&mut Scroll) -> R) -> R {
        let result = apply(&mut self.scroll.borrow_mut());
        if !self.scroll.borrow().gliding() && self.host.is_running() {
            self.host.stop();
        }
        result
    }

    /// Whether the app wrote the offset signal and the view has not jumped there so far: its
    /// jump effect runs later in the same flush. A view that published over it would lose the
    /// jump.
    fn jump_waits(&self) -> bool {
        self.signal
            .try_get_untracked()
            .is_some_and(|asked| asked.to_bits() != self.written.get().to_bits())
    }

    /// Asks the host to run a fling at `speed` dp/s along the view's axis; whether it will.
    fn start_host(&self, speed: f32) -> bool {
        self.host.start(speed, self.axis)
    }

    /// The host's latest report on the fling the content glides on; `None` when it does not
    /// glide, or before the first report.
    fn glide_report(&self) -> Option<FlingSample> {
        if self.scroll.borrow().gliding() {
            self.host.sample()
        } else {
            None
        }
    }
}

/// The position along the scroll axis.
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
        // Resolved here, where a `bars_inset` around the view is found.
        let inset = self.inset.resolve();
        // A refresh is pulled at the top, so a view that scrolls sideways has none.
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
        // The bar last, so it paints over the content.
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

/// Puts the content in the viewport, and lays them out along the axis. The content leaves room at
/// its end edge for a scroll bar that stays ([`bar::lasting_width`]): a layout change on a look or
/// density switch only. Along the axis it is padded by the content inset, so its ends rest clear of
/// the bars over them: a layout change when the inset changes.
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
    // Its full length along the axis (it never shrinks), stretched across it.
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

/// Puts `kids` in the content box, with the bar for `choice` after them where it can show. With
/// [`ScrollBar::Look`] the bar follows the density: the children are bound, and a switch builds
/// the bar or drops it while `kids`, built outside the binding, stay as they are.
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

/// The viewport's clip and focus ring, its delayed press highlights, and what it tells
/// accessibility services (`semantics`, or a plain scroll view's).
fn dress_viewport(cx: &mut BuildCx, viewport: ElementId, semantics: Option<BuildSemantics>) {
    // A scroller with no control showing takes the keyboard focus itself (see `App::key_event`):
    // its ring is the look's, with the gap in the page's colour.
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

/// The ticker that moves the content on each frame while it moves by itself; a glide follows
/// the host's latest report.
fn step_each_frame(shared: &Rc<Shared>) -> Ticker {
    let sh = shared.clone();
    ticker(move |dt_ms| {
        let report = sh.glide_report();
        // Whether it still moves is read after the tell, not taken from `advance`: a listener
        // that heard this frame's change may have started an animated scroll (a start inside
        // this call is undone by a false return) or stopped the motion. `advance` returns false
        // only when it leaves the motion `Idle`, so with no listener the two agree.
        sh.change(|scroll| scroll.advance(dt_ms, report, &mut |speed| sh.start_host(speed)));
        sh.publish();
        sh.tell_phase();
        sh.scroll.borrow().moves_by_itself()
    })
}

/// What a [`ScrollHandle`] bound to the view reaches: its scroll, its frame ticker, the app's
/// `Env::reduce_motion`, and on a list what a row call asks it.
pub(crate) struct Control {
    shared: Rc<Shared>,
    fling: Ticker,
    reduce_motion: Signal<bool>,
    row_call: Option<RowCall>,
}

impl Control {
    /// Whether the view is still there: its own signals live as long as it does.
    pub(crate) fn is_alive(&self) -> bool {
        self.shared.shown.is_alive()
    }

    /// Jumps to `dp`, as a write of the offset signal from outside does.
    pub(crate) fn jump_to(&self, dp: f32) {
        self.jump(dp, false);
    }

    /// Jumps to a list's row, whose top lies at `top` dp, and keeps the view on it (see
    /// `Scroll::bring_row`).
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

    /// Springs the content to `dp` (see `Scroll::animate_to`); with `Env::reduce_motion`, a
    /// jump there. A change a listener makes when it hears `Animating` is told after it.
    pub(crate) fn animate_to(&self, dp: f32) {
        self.animate(dp, false);
    }

    /// [`Control::animate_to`] to a list's row, whose top lies at `top` dp, keeping the view on
    /// it (see `Scroll::bring_row`).
    pub(crate) fn animate_to_row(&self, top: f32) {
        self.animate(top, true);
    }

    fn animate(&self, dp: f32, to_row: bool) {
        // Refused before anything runs: a motion on its way is left exactly as it is.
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
            // The animation replaces what moved the content: a reveal refused during a drag
            // it ended is not done over it.
            sh.refused.set(None);
            self.fling.start();
        } else {
            self.fling.stop();
        }
        sh.publish();
        sh.tell_phase();
    }

    /// The top of row `index` (clamped into the rows), in dp; `None` on a plain scroll view and
    /// on a list with no rows. The list takes it as the call itself (see [`RowCall`]), so it is
    /// asked only right before the view goes there. Read untracked: an effect that calls a handle
    /// does not follow the rows.
    pub(crate) fn call_row(&self, index: usize) -> Option<f32> {
        let row_call = self.row_call.as_ref()?;
        untrack(|| row_call(index))
    }

    /// Pages back or forward, as an accessibility page does. Whether it moved.
    pub(crate) fn page(&self, step: ScrollStep) -> bool {
        page(&self.shared, self.fling, step)
    }
}

/// Binds `handle`, when the app gave one, to the view: its calls reach the view until the
/// scope it is built in goes, or a later view binds the handle.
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

/// A scroll view's position as a measured list corrects it (see `Scroll::correct`): what the
/// list reads and moves to keep its rows still on screen when rows above them change height. The
/// list makes it and gives a clone to its view ([`ScrollView::scroll_hook`]), which binds it when
/// it is built. Unbound, or once the view is gone, it has no position and corrects nothing.
#[derive(Clone, Default)]
pub(crate) struct ScrollHook(Rc<RefCell<Weak<Shared>>>);

impl ScrollHook {
    /// Binds the hook to the view whose state is `shared`, replacing an earlier binding.
    fn bind(&self, shared: &Rc<Shared>) {
        *self.0.borrow_mut() = Rc::downgrade(shared);
    }

    fn read<R>(&self, read: impl FnOnce(&Scroll) -> R) -> Option<R> {
        let shared = self.0.borrow().upgrade()?;
        let scroll = shared.scroll.borrow();
        Some(read(&scroll))
    }

    /// The offset shown, in dp.
    pub(crate) fn offset(&self) -> Option<f32> {
        self.read(|scroll| scroll.offset)
    }

    /// The viewport's length, in dp.
    pub(crate) fn viewport(&self) -> f32 {
        self.read(Scroll::viewport).unwrap_or(0.0)
    }

    /// What moved the view last.
    pub(crate) fn last_move(&self) -> LastMove {
        self.read(Scroll::last_move).unwrap_or(LastMove::Other)
    }

    /// Whether the content moves with no finger on it.
    pub(crate) fn moves_by_itself(&self) -> bool {
        self.read(Scroll::moves_by_itself).unwrap_or(false)
    }

    /// Moves the view's position by `by_dp` for content `content_dp` long, towards the row of the
    /// last row call when its top lies at `row_top_dp` now (see `Scroll::correct`), and writes
    /// the offset signals. Not through [`Shared::change`] or a jump: no motion stops, no fling
    /// the host runs is stopped, no frame ticker starts or stops, and the phase stays, so nothing
    /// is told. A write of the offset that follows is the view's own, not a jump. It does nothing
    /// when the app wrote the offset and the view has not jumped there so far. Call with no
    /// borrow of the view held (a list's effect, a handler).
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

/// Paints the content translated back by the offset shown.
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

/// A touch stops a fling, a bounce or an animated scroll and holds the content where it is
/// (and swallows its tap). The hold ends as a drag's release at rest when the finger lifts
/// without dragging (a bounce held past an edge springs back), or when another view's pan takes
/// the touch; a drag of this view's own pan goes on from it.
fn hold_on_touch(cx: &mut BuildCx, viewport: ElementId, shared: &Rc<Shared>, fling: Ticker) {
    let focus = cx.env().focus;
    let (sh, lifted) = (shared.clone(), shared.clone());
    cx.on_down_and_end(
        viewport,
        move || {
            let swallow = sh.change(Scroll::down);
            // The held motion stops its frames too; at rest there are none.
            fling.stop();
            sh.tell_phase();
            swallow
        },
        move || {
            // A hold something else ended first (a jump, a wheel step, an animated scroll) is
            // no drag: the release leaves what moves the content as it is.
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

/// The pan along the axis drags the content, and its release flings it.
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

/// Feeds one pan event to the scroll; whether the content moves on by itself after it. A
/// release reads `Env::fling` untracked: its limits, and whether the host runs the fling.
fn apply_pan(sh: &Shared, e: PanEvent, horizontal: bool, focus: Signal<Option<ElementId>>) -> bool {
    // The content moves by a translation of the view's own dp, drawn `zoom` times as long: the
    // finger's distances on the screen are divided by it.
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
        // `Cancel`, and a phase added later: a release at rest.
        _ => release(sh, 0.0, focus),
    }
}

/// The finger lifted at `finger_v` dp/s along the axis (a pan's end, a trackpad scroll's end):
/// the content flings or springs back, under `Env::fling`, read untracked. Only a drag the
/// release ends can have had a reveal refused: a jump or a page during it ended it, and moved
/// the content where the app or the user wanted. Whether the content moves on by itself.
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

/// Wheel and trackpad scrolling along the axis. A wheel step moves the content at once, within
/// its range; a trackpad scroll is a drag with no finger on the glass: its begin stops the
/// content as a touch does, each update moves it with the drag's rubber band past an edge, and
/// its end flings or springs back as a release does. A view with nothing to scroll, and a step
/// at its edge, pass the scroll to the view around.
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

/// Feeds one scroll input to the scroll, and starts or stops the ticker for what the content
/// does after it. Whether the view takes it: always for an update or an end, which only follow
/// a begin it took.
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
                // The user moved on: a reveal refused before is not done over this.
                sh.refused.set(None);
                fling.stop();
            }
            moved
        }
        AxisScroll::Begin { delta_dp } => {
            let takes = sh.change(|scroll| {
                let takes = scroll.takes_begin(delta_dp);
                if takes {
                    // The drag replaces what moved the content: a fling stops, a bounce is
                    // grabbed where it shows.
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
        // A kind added later moves nothing and is passed on.
        _ => false,
    }
}

/// The finger is off: a reveal refused during the drag is asked again, for the element still
/// focused (the app does not ask twice for one change). The next paint places it; a jump then
/// stops whatever the release started.
fn ask_refused_reveal_again(sh: &Shared, was_dragging: bool, focus: Signal<Option<ElementId>>) {
    let again = sh
        .refused
        .take()
        .is_some_and(|asked| was_dragging && asked.is_some() && asked == focus.get_untracked());
    if again {
        reveal_focus_again();
    }
}

/// A focused field's caret is kept in view (see [`ScrollView`]); an ask during a drag waits for
/// the release.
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

/// An accessibility page jumps a page and stops any motion.
fn page_on_ask(cx: &mut BuildCx, viewport: ElementId, shared: &Rc<Shared>, fling: Ticker) {
    let sh = shared.clone();
    cx.on_scroll_page(viewport, move |step| page(&sh, fling, step));
}

/// Jumps a page back or forward (see `Scroll::page`) and stops any motion. Whether it moved.
fn page(sh: &Shared, fling: Ticker, step: ScrollStep) -> bool {
    let moved = sh.change(|scroll| scroll.page(step));
    if moved {
        // The user moved on: a reveal refused before is not done over this.
        sh.refused.set(None);
        fling.stop();
        sh.publish();
    }
    sh.tell_phase();
    moved
}

/// Tells accessibility services where it is scrolled, and clamps the offset when the content
/// or the viewport changes size. The physics gets the inset with the sizes, so a reveal and a
/// page keep to the box between the bars.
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
        // The keys read it too: a row under a bar is not in view for them.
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

/// Tells the physics how many physical pixels a dp is, for the bounce's half-pixel rest rule.
fn follow_scale(cx: &mut BuildCx, shared: &Rc<Shared>) {
    let scale = cx.env().scale;
    let sh = shared.clone();
    effect(move || sh.scroll.borrow_mut().set_scale(scale.get()));
}

/// Jumps to `to` (see `Scroll::jump`), stopping any motion and its frames. Returns whether it
/// jumped: not for a value that is not finite.
fn jump(shared: &Shared, fling: Ticker, to: f32) -> bool {
    let jumped = shared.change(|scroll| scroll.jump(to));
    if jumped {
        // The app's jump wins over a reveal refused before it.
        shared.refused.set(None);
        fling.stop();
    }
    jumped
}

/// Jumps: a write to the offset signal that is not the view's own.
fn jump_on_outside_writes(shared: Rc<Shared>, fling: Ticker) {
    let s = shared.signal;
    effect(move || {
        // Disposed by the app before the view: no more jumps.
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
            // Clamped or refused: the signal shows where it is.
            shared.write(now);
        }
        shared.tell_phase();
    });
}

// Its fake host's reports serve the shift tests too (`scroll/tests/shift.rs`).
#[cfg(test)]
pub(super) mod tests;
