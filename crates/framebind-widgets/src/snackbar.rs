//! Snackbars: a short message at the bottom of the screen, with at most one action, that goes
//! by itself. A [`snackbar_host`] wraps a screen and shows them; [`show_snackbar`] and
//! [`Snackbar::show`] send one to the host built last in the app that calls them.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use framebind_core::{
    Align, Axis, BuildCx, Dimension, Direction, Edges, ElementId, Justify, LayoutStyle, Offsets,
    PanPhase, Position, Rgba, Role, Scope, Semantics, Signal, SpringConfig, Ticker, Timer,
    Transform, Urgency, View, Visual, after, announce, app_local, signal, ticker, untrack, warn,
};

use crate::containers::hidden;
use crate::focus_ring::focus_ring;
use crate::hover::{Hover, blended, half_way};
use crate::look::{ThemeSource, theme_source};
use crate::material::{Material, MaterialRole};
use crate::overlay_warnings;
use crate::scroll::InsetSource;
use crate::settle::{RestFrame, spring_toward, valid_scale};
use crate::text_value::TextValue;
use crate::theme::{ColorRole, RADIUS, SPACE, Theme, TypeRole};

/// How long a snackbar without an action shows, in ms.
const SHOW_MS: u32 = 4_000;
/// How long one with an action shows, in ms: time to read it and reach the action.
const SHOW_ACTION_MS: u32 = 10_000;
/// The widest a snackbar gets, in dp.
const MAX_WIDTH: f32 = 560.0;
/// A swipe down this far (dp), or released this fast downwards (dp/s), dismisses it.
const DISMISS_DP: f32 = 32.0;
const DISMISS_VELOCITY: f32 = 300.0;

/// The app's snackbar hosts, oldest first: a snackbar goes to the last live one. Per app
/// (`app_local`), so every host in it was built in the app that looks: two apps on one thread
/// never reach each other's hosts.
#[derive(Default)]
struct SnackbarHosts(RefCell<Vec<Weak<Host>>>);

/// A snackbar's action, run at most once: taken out when it runs.
type ActionOnce = Rc<Cell<Option<Box<dyn FnOnce()>>>>;

/// What a host shows: one snackbar at a time.
struct Shown {
    /// Tells this snackbar from the next one, so a late timer leaves the next alone.
    id: u64,
    message: Rc<str>,
    action: Option<(Rc<str>, ActionOnce)>,
}

impl Clone for Shown {
    fn clone(&self) -> Shown {
        Shown {
            id: self.id,
            message: Rc::clone(&self.message),
            action: self
                .action
                .as_ref()
                .map(|(label, f)| (Rc::clone(label), Rc::clone(f))),
        }
    }
}

/// A host's state, reached through [`SnackbarHosts`].
struct Host {
    /// The host's scope: its timers belong there, so they go with it.
    scope: Option<Scope>,
    current: Signal<Option<Shown>>,
    timer: Cell<Option<Timer>>,
    next_id: Cell<u64>,
}

impl Host {
    /// Hides the current snackbar and cancels its timer.
    fn dismiss(&self) {
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
        if self.current.try_with(Option::is_some) == Some(true) {
            self.current.set(None);
        }
    }

    fn show(self: &Rc<Host>, s: Snackbar) {
        // A backstop: `host` passes over a host whose scope is being freed, so this is not
        // reached through it. Should it be, the snackbar shows nowhere, as with no host,
        // rather than `Signal::set` panicking on the dead signal.
        if !self.current.is_alive() {
            warn("SnackbarWithoutHost", 1);
            return;
        }
        let Snackbar { message, action } = s;
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let ms = if action.is_some() {
            SHOW_ACTION_MS
        } else {
            SHOW_MS
        };
        // The one read of the message, and not tracked: an effect that shows a snackbar does
        // not follow what the closure reads.
        let message: Rc<str> = Rc::from(untrack(|| message.get()));
        announce(message.to_string(), Urgency::Polite);
        self.current.set(Some(Shown {
            id,
            message,
            action: action.map(|(label, f)| {
                (
                    Rc::from(untrack(|| label.get())),
                    Rc::new(Cell::new(Some(f))),
                )
            }),
        }));
        let current = self.current;
        let leave = move || {
            if current.try_with(|c| c.as_ref().map(|s| s.id)) == Some(Some(id)) {
                current.set(None);
            }
        };
        let timer = match self.scope {
            Some(scope) => scope.run(|| after(ms, leave)),
            None => after(ms, leave),
        };
        self.timer.set(Some(timer));
    }
}

/// The entries of the current app's [`SnackbarHosts`], live or not: for the tests, which
/// check it stays bounded. Call it inside the app's runtime.
#[cfg(test)]
pub(crate) fn host_entries() -> usize {
    app_local::<SnackbarHosts>().0.borrow().len()
}

#[cfg(test)]
thread_local! {
    /// Hosts [`host`] passed over because their scope was being freed, for the tests.
    static DEAD_HOSTS_SKIPPED: Cell<usize> = const { Cell::new(0) };
}

/// How many hosts [`host`] has passed over on this thread because their signal was gone
/// while the host itself was still alive (its scope being freed): for the tests, which check
/// they reach that state.
#[cfg(test)]
pub(crate) fn dead_hosts_skipped() -> usize {
    DEAD_HOSTS_SKIPPED.with(Cell::get)
}

/// The host built last in the current app that is still alive. A host whose scope is being
/// freed (its `Rc` still held by what the scope is dropping, its signal already gone) is passed
/// over, so a snackbar shown then goes to the next live host, not nowhere.
fn host() -> Option<Rc<Host>> {
    let hosts = app_local::<SnackbarHosts>();
    let mut hosts = hosts.0.borrow_mut();
    hosts.retain(|h| h.strong_count() > 0);
    hosts.iter().rev().filter_map(Weak::upgrade).find(|h| {
        let live = h.current.is_alive();
        #[cfg(test)]
        if !live {
            DEAD_HOSTS_SKIPPED.with(|n| n.set(n.get() + 1));
        }
        live
    })
}

/// A snackbar to show: see [`snackbar`].
///
/// Its texts are [`TextValue`]s like every text option. A closure is read once, when the
/// snackbar shows, and the bar keeps what it gave: a snackbar is shown once and gone, so
/// unlike the text of a widget that stays on screen it does not follow the signals the
/// closure reads.
#[must_use = "a snackbar is seen only once `show` is called"]
pub struct Snackbar {
    message: TextValue,
    action: Option<(TextValue, Box<dyn FnOnce()>)>,
}

/// A snackbar saying `message`; [`show`](Snackbar::show) it. A closure is read once, when it
/// shows (the announcement reads the same text), and is not followed while the bar is up; a
/// snackbar that is never shown never reads it.
///
/// ```
/// use framebind_core::View;
/// use framebind_widgets::{button, snackbar, snackbar_host};
///
/// fn app() -> impl View {
///     snackbar_host(button("Archive").on_tap(|| {
///         snackbar("Archived").button("Undo", || { /* put it back */ }).show();
///     }))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn snackbar(message: impl Into<TextValue>) -> Snackbar {
    Snackbar {
        message: message.into(),
        action: None,
    }
}

impl Snackbar {
    /// Adds a button named `label` (one; a later call replaces it). A tap on it runs `f` once
    /// and dismisses the snackbar, so `f` is an `FnOnce`: a closure that works as a
    /// [`Dialog::button`](crate::Dialog::button) handler works here too. A closure label is
    /// read once, when the snackbar shows, as the message is. A snackbar with a button shows
    /// for 10 s instead of 4.
    pub fn button(mut self, label: impl Into<TextValue>, f: impl FnOnce() + 'static) -> Snackbar {
        self.action = Some((label.into(), Box::new(f)));
        self
    }

    /// Shows it in the [`snackbar_host`] built last in this app (that is still there), in place
    /// of the one it shows now, and announces the message to accessibility services
    /// (politely). With no live host (a host whose scope is being freed is passed over) it
    /// shows nowhere and raises a `SnackbarWithoutHost` warning for the host's log. Call it
    /// inside the runtime (a handler, an effect,
    /// [`App::update`](framebind_core::App::update)).
    pub fn show(self) {
        overlay_warnings::note_snackbar_shown();
        match host() {
            Some(host) => host.show(self),
            None => warn("SnackbarWithoutHost", 1),
        }
    }
}

/// Shows `message` in a snackbar with no action: [`snackbar`] then [`Snackbar::show`]. A
/// closure is read once, when the snackbar shows, and not followed while it is up; the read
/// subscribes nothing, so calling this inside an effect does not rerun the effect when the
/// closure's signals change.
pub fn show_snackbar(message: impl Into<TextValue>) {
    snackbar(message).show();
}

/// A snackbar host: see [`snackbar_host`].
#[must_use]
pub struct SnackbarHost {
    content: Box<dyn View>,
}

/// Wraps a screen (`content`, in a column that fills its parent: give `content` `grow` to
/// fill the height) and provides the place where snackbars show: at its bottom, above the
/// safe area's bottom edge and above a bar that floats over the screen's bottom (the end of a
/// [`bars_inset`](crate::bars_inset) around the host), at most 560 dp wide. Touches beside a
/// snackbar reach the screen.
///
/// It shows one snackbar at a time: a new one replaces the one showing. Each goes after 4 s
/// (10 s with an action), when its action is tapped, or when it is swiped down (a shorter
/// swipe springs it back); its timer belongs to the host and goes with it. A snackbar is an
/// `OnSurface` bar with its message in `Surface` (Body type) and its action button, at least
/// `Controls::control_height` tall (never under `Controls::min_target`: 48 dp at `Touch` in the
/// default look). To accessibility services its message is a label and its action a button; the
/// message is also announced when it shows.
///
/// [`show_snackbar`] sends to the host built last in the calling app that is still there, so
/// give each screen that shows snackbars a host of its own (a covered screen's host is built
/// before the top one's). Another app on the same thread never gets it.
///
/// Do not show a snackbar while a [`dialog`](crate::dialog()) is open: show it once the
/// dialog has closed. A snackbar shown during a dialog paints above the dialog's scrim and
/// takes touches there, but it is behind the modal dialog for accessibility services and the
/// keyboard, which cannot reach it or its action. (The fix is a window-level overlay layer
/// that orders the two; the framework has none yet.)
pub fn snackbar_host(content: impl View + 'static) -> SnackbarHost {
    SnackbarHost {
        content: Box::new(content),
    }
}

impl View for SnackbarHost {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let env = cx.env();
        let (source, safe_area) = (theme_source(cx), env.safe_area);
        let bars = InsetSource::Bars.resolve();
        let current = signal(None::<Shown>);
        let host = Rc::new(Host {
            scope: Scope::current(),
            current,
            timer: Cell::new(None),
            next_id: Cell::new(0),
        });
        {
            let hosts = app_local::<SnackbarHosts>();
            let mut hosts = hosts.0.borrow_mut();
            // Hosts that went without showing anything leave dead entries: drop them here too,
            // so the list stays as long as the live hosts.
            hosts.retain(|h| h.strong_count() > 0);
            hosts.push(Rc::downgrade(&host));
        }
        // The registry holds it weakly; the host's scope owns it, and its timer goes with it.
        let owned = Rc::clone(&host);
        framebind_core::on_cleanup(move || {
            if let Some(timer) = owned.timer.take() {
                timer.cancel();
            }
        });

        let root = cx.element();
        let content = self.content.build(cx);
        // Where the snackbar shows: a strip at the bottom that passes touches through.
        let place = cx.element();
        cx.bind_layout(place, move || LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                start: Some(SPACE.l),
                end: Some(SPACE.l),
                bottom: Some(safe_area.get().bottom.max(bars.get().end()) + SPACE.l),
                ..Offsets::default()
            },
            align_items: Align::Center,
            ..LayoutStyle::default()
        });
        cx.set_pass_through(place, true);
        cx.set_on_top(place, true);
        cx.set_children(root, &[content, place]);
        cx.bind_layout(root, || LayoutStyle {
            direction: Direction::Column,
            grow: 1.0,
            ..LayoutStyle::default()
        });
        let shown = framebind_core::memo(move || current.with(|c| c.as_ref().map(|s| s.id)));
        cx.bind_children(place, move |cx| {
            if shown.get().is_none() {
                return Vec::new();
            }
            let Some(s) = current.get_untracked() else {
                return Vec::new();
            };
            vec![bar(cx, &host, s, source)]
        });
        root
    }
}

/// The colours of what is on a snackbar: on the inverse fill (`Solid(OnSurface)`, the default) they
/// are the inverse ones; on any other solid fill and on glass, which shows the page, they are the
/// page's own.
struct Inks {
    words: Rgba,
    /// The action's fill while it is pressed, and half of it under the pointer.
    pressed: Rgba,
    /// The action's focus ring. `Focus` is made for a surface, and on the inverse fill of the
    /// default look's dark theme it is 2.86:1.
    ring: Rgba,
}

impl Inks {
    fn of(theme: &Theme) -> Inks {
        let c = &theme.colors;
        match theme.materials.get(MaterialRole::Snackbar) {
            Material::Solid(ColorRole::OnSurface) => Inks {
                words: c.surface,
                pressed: c.on_surface_muted,
                ring: c.surface,
            },
            Material::Solid(_) | Material::Glass(_) => Inks {
                words: c.on_surface,
                pressed: c.fill_pressed,
                ring: c.focus,
            },
        }
    }
}

/// One snackbar.
fn bar(cx: &mut BuildCx, host: &Rc<Host>, s: Shown, source: ThemeSource) -> ElementId {
    let e = cx.element();
    let message: Rc<str> = Rc::clone(&s.message);
    let label = cx.text(
        move || message.to_string(),
        move || {
            let t = source.get();
            (
                t.type_scale.get(TypeRole::Body).text_style(),
                Inks::of(&t).words,
            )
        },
    );
    let mut kids = vec![label];
    cx.bind_layout(label, || LayoutStyle {
        grow: 1.0,
        shrink: 1.0,
        ..LayoutStyle::default()
    });
    if let Some((name, f)) = s.action {
        kids.push(action(cx, host, name, f, source));
    }
    cx.set_children(e, &kids);
    cx.bind_layout(e, move || LayoutStyle {
        direction: Direction::Row,
        align_items: Align::Center,
        justify: Justify::SpaceBetween,
        gap: SPACE.s,
        padding: Edges {
            start: SPACE.l,
            end: SPACE.s,
            top: SPACE.xs,
            bottom: SPACE.xs,
        },
        width: Dimension::Percent(100.0),
        max_width: Dimension::Dp(MAX_WIDTH),
        min_height: Dimension::Dp(source.get().controls.tap_height()),
        ..LayoutStyle::default()
    });
    // A swipe down moves it with the finger (a transform on a wrapper, which moves its child:
    // the bar) and, far or fast enough, dismisses it; otherwise it springs back.
    let drop_by = signal(0.0_f32);
    let back = spring_back(cx, drop_by);
    cx.bind_visual(e, move || {
        let theme = source.get();
        let bar = source.surface(&theme, MaterialRole::Snackbar);
        theme.levels.snackbar.visual(&theme.colors, bar)
    });
    let wrapper = cx.element();
    cx.set_children(wrapper, &[e]);
    cx.bind_layout(wrapper, || LayoutStyle {
        direction: Direction::Column,
        align_items: Align::Center,
        width: Dimension::Percent(100.0),
        ..LayoutStyle::default()
    });
    cx.bind_transform(wrapper, move || Transform::translate(0.0, drop_by.get()));
    // As wide as the host: beside the bar (on a wide window), and in the strip a dragged bar
    // uncovers, touches go to what is behind. The bar, its child, is still hit where it is.
    cx.set_pass_through(wrapper, true);
    bind_swipe_down(cx, e, host, drop_by, back);
    wrapper
}

/// The spring that brings a dropped bar back: a ticker that moves `drop_by` (dp) to 0 and ends
/// by the half-pixel rule at the density the bar is drawn at, as every spring in this crate
/// does. The bar's own state is `drop_by` and the speed the ticker keeps, which a drag resets.
#[derive(Clone)]
struct SpringBack {
    ticker: Ticker,
    speed: Rc<Cell<f32>>,
}

fn spring_back(cx: &mut BuildCx, drop_by: Signal<f32>) -> SpringBack {
    let scale = cx.env().scale;
    let speed = Rc::new(Cell::new(0.0_f32));
    let v = speed.clone();
    let mut frame = RestFrame::new();
    let ticker = ticker(move |dt_ms| {
        let (mut x, mut speed) = (drop_by.get_untracked(), v.get());
        let rest_ms = frame.judge_by(dt_ms);
        let scale = valid_scale(scale.get_untracked());
        let moving = spring_toward(
            SpringConfig::SNAPPY,
            &mut x,
            &mut speed,
            0.0,
            (dt_ms, rest_ms),
            scale,
        );
        v.set(speed);
        drop_by.set(x);
        moving
    });
    SpringBack { ticker, speed }
}

/// A swipe down on the bar `e` moves it with the finger (through `drop_by`) and, far or fast
/// enough, dismisses it from `host`; otherwise it springs back (`back`).
fn bind_swipe_down(
    cx: &mut BuildCx,
    e: ElementId,
    host: &Rc<Host>,
    drop_by: Signal<f32>,
    back: SpringBack,
) {
    let h = Rc::downgrade(host);
    cx.on_pan(e, Axis::Vertical, move |p| match p.phase {
        PanPhase::Start | PanPhase::Update => {
            // The bar moves by a translation of its own dp, which is drawn `zoom` times as long
            // (the host may be in a scaled subtree): the finger's screen distance is divided.
            let dy = p.dy.max(0.0) / p.zoom;
            back.ticker.stop();
            back.speed.set(0.0);
            drop_by.set(dy);
        }
        // `End`, `Cancel`, and a phase added later: only an `End` may dismiss. The dismiss
        // distance and speed stay in screen dp on purpose: a swipe is far or fast enough by how
        // the finger moves on the screen, whatever scale the bar is drawn at.
        _ => {
            let gone = p.phase == PanPhase::End && (p.dy >= DISMISS_DP || p.vy >= DISMISS_VELOCITY);
            back.ticker.start();
            if gone && let Some(h) = h.upgrade() {
                h.dismiss();
            }
        }
    });
}

/// The action's button, in the snackbar's [`Inks`]. Its focus ring has the look's width, offset and
/// gap, the gap in the snackbar's own fill.
fn action(
    cx: &mut BuildCx,
    host: &Rc<Host>,
    name: Rc<str>,
    f: ActionOnce,
    source: ThemeSource,
) -> ElementId {
    let e = cx.element();
    let shown: Rc<str> = Rc::clone(&name);
    let label = cx.text(
        move || shown.to_string(),
        move || {
            let t = source.get();
            (
                t.type_scale
                    .get(TypeRole::Label)
                    .text_style()
                    .with_max_lines(Some(1)),
                Inks::of(&t).words,
            )
        },
    );
    cx.set_children(e, &[label]);
    cx.bind_semantics(label, hidden);
    let (pressed, hover) = (signal(false), Hover::new());
    cx.bind_layout(e, move || LayoutStyle {
        direction: Direction::Row,
        align_items: Align::Center,
        justify: Justify::Center,
        padding: Edges {
            start: SPACE.m,
            end: SPACE.m,
            ..Edges::ZERO
        },
        min_height: Dimension::Dp(source.get().controls.tap_height()),
        shrink: 0.0,
        ..LayoutStyle::default()
    });
    cx.bind_visual(e, move || {
        let theme = source.get();
        let inks = Inks::of(&theme);
        let hover = hover.strength(true);
        let fill = if pressed.get() {
            Some(inks.pressed)
        } else {
            blended(None, half_way(None, inks.pressed), hover)
        };
        let visual = Visual::default().background(fill).radii([RADIUS.full; 4]);
        let under = theme
            .materials
            .get(MaterialRole::Snackbar)
            .fill(&theme.colors);
        focus_ring(visual, &theme, under).focus_ring(inks.ring)
    });
    cx.on_press_change(e, move |down| pressed.set(down));
    hover.follow(cx, e);
    let h = Rc::downgrade(host);
    cx.on_tap(e, move || {
        // Dismissed first, so a snackbar the action shows stays.
        if let Some(h) = h.upgrade() {
            h.dismiss();
        }
        // Once: a second tap before the snackbar goes runs nothing.
        if let Some(f) = f.take() {
            f();
        }
    });
    cx.bind_semantics(e, move || Semantics {
        role: Role::Button,
        label: Some(name.to_string()),
        ..Semantics::default()
    });
    e
}
