//! Snackbars: a short message at the bottom of the screen that goes by itself.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use framebind_core::{
    Align, Axis, BuildCx, Dimension, Direction, Edges, ElementId, Justify, LayoutStyle, Offsets,
    PanPhase, Position, Rgba, Role, Scope, Semantics, Signal, SpringConfig, Ticker, Timer,
    Transform, Urgency, View, Visual, after, announce, app_local, memo, on_cleanup, signal, ticker,
    untrack, warn,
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

const SHOW_MS: u32 = 4_000;
/// Time to read it and reach the action.
const SHOW_ACTION_MS: u32 = 10_000;
const MAX_WIDTH: f32 = 560.0;
/// A swipe down dismisses the snackbar after this distance (dp) or at this speed (dp/s).
const DISMISS_DP: f32 = 32.0;
const DISMISS_VELOCITY: f32 = 300.0;

/// The app's snackbar hosts, oldest first. A snackbar goes to the last live one.
#[derive(Default)]
struct SnackbarHosts(RefCell<Vec<Weak<Host>>>);

/// Taken out when it runs.
type ActionOnce = Rc<Cell<Option<Box<dyn FnOnce()>>>>;

struct Shown {
    /// Lets a late timer leave the next snackbar alone.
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

struct Host {
    /// The host's timers belong to its scope and go with it.
    scope: Option<Scope>,
    current: Signal<Option<Shown>>,
    timer: Cell<Option<Timer>>,
    next_id: Cell<u64>,
}

impl Host {
    /// Hides the snackbar and cancels its timer.
    fn dismiss(&self) {
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
        if self.current.try_with(Option::is_some) == Some(true) {
            self.current.set(None);
        }
    }

    fn show(self: &Rc<Host>, s: Snackbar) {
        // `host` skips a host whose scope is being freed. If one gets here anyway, setting its
        // signal would panic.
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
        // Untracked: an effect that shows a snackbar must not follow the message.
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

/// How many entries the current app has, live or not.
#[cfg(test)]
pub(crate) fn host_entries() -> usize {
    app_local::<SnackbarHosts>().0.borrow().len()
}

#[cfg(test)]
thread_local! {
    /// Counts the hosts that [`host`] skipped.
    static DEAD_HOSTS_SKIPPED: Cell<usize> = const { Cell::new(0) };
}

/// How many hosts on this thread were skipped because their scope was being freed.
#[cfg(test)]
pub(crate) fn dead_hosts_skipped() -> usize {
    DEAD_HOSTS_SKIPPED.with(Cell::get)
}

/// The last host in the current app that is still alive. While a scope is freed its host can
/// outlive its signal, and is skipped.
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
#[must_use = "a snackbar is seen only once `show` is called"]
pub struct Snackbar {
    message: TextValue,
    action: Option<(TextValue, Box<dyn FnOnce()>)>,
}

/// A short message at the bottom of the screen. Call [`show`](Snackbar::show) on it. It goes by
/// itself after 4 s, or 10 s with a [button](Snackbar::button).
///
/// A closure is read once, when the snackbar shows, and is not followed after that.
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
    /// Adds a button. A tap dismisses the snackbar and runs `f`. There is one button: a second call
    /// replaces it.
    pub fn button(mut self, label: impl Into<TextValue>, f: impl FnOnce() + 'static) -> Snackbar {
        self.action = Some((label.into(), Box::new(f)));
        self
    }

    /// Shows it in the [`snackbar_host`] of this app that was built last, in place of the one that
    /// shows, and announces the message to screen readers. Without a host it only logs a
    /// `SnackbarWithoutHost` warning. Call it inside the runtime, such as in a handler.
    pub fn show(self) {
        overlay_warnings::note_snackbar_shown();
        match host() {
            Some(host) => host.show(self),
            None => warn("SnackbarWithoutHost", 1),
        }
    }
}

/// Shows `message` in a snackbar without a button. See [`snackbar`].
pub fn show_snackbar(message: impl Into<TextValue>) {
    snackbar(message).show();
}

/// A snackbar host: see [`snackbar_host`].
#[must_use]
pub struct SnackbarHost {
    content: Box<dyn View>,
}

/// Wraps a screen and shows its snackbars at the bottom, above the safe area and any bar that
/// floats there ([`bars_inset`](crate::bars_inset)). `content` is in a column that fills the
/// parent: let it [`grow`](crate::Flex::grow) to fill the height.
///
/// It shows one snackbar at a time. A swipe down dismisses it.
///
/// Snackbars go to the host built last, so give each screen that shows them its own host. Show one
/// after a [`dialog`](crate::dialog()) has closed: over an open dialog, screen readers and the
/// keyboard cannot reach it.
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
            // Hosts that never showed anything leave dead entries.
            hosts.retain(|h| h.strong_count() > 0);
            hosts.push(Rc::downgrade(&host));
        }
        // The registry holds the host weakly. Its scope owns it.
        let owned = Rc::clone(&host);
        on_cleanup(move || {
            if let Some(timer) = owned.timer.take() {
                timer.cancel();
            }
        });

        let root = cx.element();
        let content = self.content.build(cx);
        // A strip at the bottom that lets touches through.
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
        let shown = memo(move || current.with(|c| c.as_ref().map(|s| s.id)));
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

/// The colours on a snackbar: inverse ones on the inverse fill of the default look, and the page's
/// own on any other fill and on glass.
struct Inks {
    words: Rgba,
    /// The action's fill while it is pressed. Half of it under the pointer.
    pressed: Rgba,
    /// `Focus` has too little contrast on the inverse fill.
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
    // A transform moves an element's children, so the bar sits in a wrapper that the swipe moves.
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
    // The wrapper is as wide as the host. Beside the bar, touches go to what is behind it.
    cx.set_pass_through(wrapper, true);
    bind_swipe_down(cx, e, host, drop_by, back);
    wrapper
}

/// The spring that brings a dropped bar back to 0.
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

/// Moves the bar with the finger, and dismisses it or lets it spring back.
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
            // The host may be in a scaled subtree. The bar moves in its own dp and the finger in
            // screen dp.
            let dy = p.dy.max(0.0) / p.zoom;
            back.ticker.stop();
            back.speed.set(0.0);
            drop_by.set(dy);
        }
        // Only an `End` may dismiss. The distance and the speed are in screen dp on purpose: they
        // measure the finger.
        _ => {
            let gone = p.phase == PanPhase::End && (p.dy >= DISMISS_DP || p.vy >= DISMISS_VELOCITY);
            back.ticker.start();
            if gone && let Some(h) = h.upgrade() {
                h.dismiss();
            }
        }
    });
}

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
        // First, so that a snackbar which the action shows stays.
        if let Some(h) = h.upgrade() {
            h.dismiss();
        }
        // A second tap runs nothing.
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
