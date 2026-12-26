//! The Gestures page: a tap counter, a long-press target, and a card to drag anywhere that
//! springs back to its place when let go.
//!
//! Accessibility services and keyboards cannot hold or drag, so activating the long-press
//! target does what a hold does, and activating the card moves it to the centre, as a drag
//! there and a release do.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    Align, Animated, Axis, BuildCx, Edges, ElementId, FlingConfig, LayoutStyle, LiveRegion,
    PanEvent, PanPhase, Role, Semantics, Signal, SpringConfig, Timer, Transform, View, Visual,
    after, signal, spring,
};
use framebind_widgets::{
    ButtonVariant, ColorRole, RADIUS, SPACE, TypeRole, button, card, column, default_theme, row,
    scroll_view, spacer, text,
};

use crate::{Gallery, card_header, top_bar};

/// How long "long-pressed" shows, in ms.
const HELD_MS: u32 = 1_000;

/// A release velocity (dp/s) for the spring: a coordinate that is not finite is 0, and a speed
/// above `fling`'s `max_speed` (the host's fling speed, as a scroll view's release is capped
/// at) is brought down to it, keeping the direction: a faster release would throw the card far
/// off the screen. The limits are checked first, since an app can write any into
/// [`Env::fling`](framebind_core::Env::fling).
pub(crate) fn release_velocity(vx: f32, vy: f32, fling: FlingConfig) -> (f32, f32) {
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let (vx, vy) = (finite(vx), finite(vy));
    let max = f64::from(fling.checked().max_speed);
    // In f64: f32::MAX squared is not finite, and the cap comes out exact.
    let speed = f64::from(vx).hypot(f64::from(vy));
    if speed > max {
        let k = max / speed;
        ((f64::from(vx) * k) as f32, (f64::from(vy) * k) as f32)
    } else {
        (vx, vy)
    }
}

/// Runs in the screen's own scope. The cards scroll under the top bar, so in landscape they
/// keep their height instead of being squeezed over each other.
pub(crate) fn screen(g: Gallery) -> impl View {
    column((
        top_bar(g, "Gestures"),
        scroll_view((column((tap_card(), long_press_card(), drag_area()))
            .gap(SPACE.m)
            .padding(SPACE.l),))
        .under_bars(),
    ))
    .grow(1.0)
}

fn tap_card() -> impl View {
    let taps = signal(0_u32);
    card((
        card_header("Taps", "a tap fires on release"),
        row((
            // Named, so its Title type does not make it a heading: it names no section.
            text(move || format!("{} taps", taps.get()))
                .style(TypeRole::Title)
                .name("Taps")
                .live(LiveRegion::Polite),
            spacer(),
            button("Tap").on_tap(move || taps.set(taps.get_untracked().saturating_add(1))),
            button("Reset")
                .variant(ButtonVariant::Tonal)
                .on_tap(move || taps.set(0)),
        ))
        .align(Align::Center)
        .gap(SPACE.s),
    ))
    .gap(SPACE.s)
}

/// A target that shows "long-pressed" for a second after a 500 ms hold.
fn long_press_card() -> impl View {
    card((
        card_header("Long press", "hold for half a second"),
        long_press_target(),
    ))
    .gap(SPACE.s)
}

/// What the long-press target shows.
fn held_line(held: bool) -> &'static str {
    if held {
        "long-pressed"
    } else {
        "press and hold here"
    }
}

fn long_press_target() -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let dark = cx.env().dark;
        let held = signal(false);
        let timer: Cell<Option<Timer>> = Cell::default();
        let e = cx.element();
        let line = text(move || held_line(held.get()).to_owned())
            .style(TypeRole::Headline)
            .build(cx);
        cx.set_children(e, &[line]);
        cx.bind_layout(e, || LayoutStyle {
            padding: Edges::all(SPACE.l),
            align_items: Align::Center,
            ..LayoutStyle::default()
        });
        cx.bind_visual(e, move || {
            let c = default_theme(dark.get()).colors;
            Visual::default()
                .background(if held.get() {
                    c.outline
                } else {
                    c.surface_pressed
                })
                .radii([RADIUS.m; 4])
        });
        // The timer belongs to this element's scope (an `after` set by a handler belongs to the
        // scope the handler was registered in), so a popped page drops it unrun.
        let hold = Rc::new(move || {
            held.set(true);
            if let Some(old) = timer.take() {
                old.cancel();
            }
            timer.set(Some(after(HELD_MS, move || held.set(false))));
        });
        let h = Rc::clone(&hold);
        cx.on_long_press(e, move || h());
        // A service's click (or Enter on a keyboard) holds it at once.
        cx.on_activate(e, move || hold());
        // A button named by what it shows, which is not read a second time; the change of name
        // is announced, so a service user hears the hold take.
        cx.bind_semantics(e, move || Semantics {
            role: Role::Button,
            label: Some(held_line(held.get()).to_owned()),
            live: LiveRegion::Polite,
            ..Semantics::default()
        });
        cx.bind_semantics(line, || Semantics {
            hidden: true,
            ..Semantics::default()
        });
        e
    }
}

/// `view`, hidden from accessibility services: what its parent says already covers it.
fn unread(view: impl View + 'static) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = view.build(cx);
        cx.bind_semantics(e, || Semantics {
            hidden: true,
            ..Semantics::default()
        });
        e
    }
}

/// The rest of the page: a card that follows the finger anywhere (it paints over the cards
/// above it, within the page's scroll view) and springs back with [`SpringConfig::BOUNCY`] on
/// release, from at most the host's fling speed ([`release_velocity`]).
fn drag_area() -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let area = cx.element();
        cx.bind_layout(area, || LayoutStyle {
            grow: 1.0,
            align_items: Align::Start,
            ..LayoutStyle::default()
        });
        let target: Signal<(f32, f32)> = signal((0.0, 0.0));
        let x = spring(move || target.get().0, SpringConfig::BOUNCY);
        let y = spring(move || target.get().1, SpringConfig::BOUNCY);
        cx.bind_transform(area, move || Transform::translate(x.get(), y.get()));
        let c = card((
            unread(text("Drag me anywhere").style(TypeRole::Headline)),
            unread(
                text("I spring back when you let go")
                    .style(TypeRole::Caption)
                    .color(ColorRole::OnSurfaceMuted),
            ),
        ))
        .gap(SPACE.xs)
        .build(cx);
        cx.set_children(area, &[c]);
        let follow = move |at: (f32, f32)| {
            target.set(at);
            x.set_position(at.0);
            y.set_position(at.1);
            // Held still under the finger, not drifting with an earlier bounce.
            x.set_velocity(0.0);
            y.set_velocity(0.0);
        };
        centre_on_activate(cx, (area, c), follow, target);
        follow_drags(cx, c, (x, y), target, follow);
        area
    }
}

/// Neither a service nor a keyboard can drag: activating the card (a service's click, Enter
/// or Space) puts it in the middle of its area, as a drag there would, and lets go of it at
/// rest, so it springs back. Also names the card for accessibility services.
fn centre_on_activate(
    cx: &mut BuildCx,
    (area, c): (ElementId, ElementId),
    follow: impl Fn((f32, f32)) + 'static,
    target: Signal<(f32, f32)>,
) {
    let (area_box, card_box) = (cx.frame_signal(area), cx.frame_signal(c));
    cx.on_activate(c, move || {
        let (a, k) = (area_box.get_untracked(), card_box.get_untracked());
        let centre = |free: f32| {
            if free.is_finite() {
                free.max(0.0) / 2.0
            } else {
                0.0
            }
        };
        follow((centre(a.w - k.w), centre(a.h - k.h)));
        target.set((0.0, 0.0));
    });
    // One stop, named by what activating it does; its texts are not read as well.
    cx.bind_semantics(c, || Semantics {
        role: Role::Button,
        label: Some("Draggable card. Activate to move to centre".to_owned()),
        ..Semantics::default()
    });
}

/// A drag moves the card `c` with the finger (through `follow`); a release lets it spring back
/// from its release speed.
fn follow_drags(
    cx: &mut BuildCx,
    c: ElementId,
    (x, y): (Animated, Animated),
    target: Signal<(f32, f32)>,
    follow: impl Fn((f32, f32)) + 'static,
) {
    let fling = cx.env().fling;
    // Where the card would be with the finger at its Down point.
    let base = Cell::new((0.0_f32, 0.0_f32));
    cx.on_pan(c, Axis::Both, move |e: PanEvent| {
        if !(e.dx.is_finite() && e.dy.is_finite()) {
            return;
        }
        match e.phase {
            PanPhase::Start => {
                // Grabbed where it is, even mid-bounce: no jump by the touch slop.
                base.set((x.get_untracked() - e.dx, y.get_untracked() - e.dy));
                let (bx, by) = base.get();
                follow((bx + e.dx, by + e.dy));
            }
            PanPhase::Update => {
                let (bx, by) = base.get();
                follow((bx + e.dx, by + e.dy));
            }
            PanPhase::End => {
                target.set((0.0, 0.0));
                let (vx, vy) = release_velocity(e.vx, e.vy, fling.get_untracked());
                x.set_velocity(vx);
                y.set_velocity(vy);
            }
            // `Cancel`, and a phase added later: the card springs home.
            _ => target.set((0.0, 0.0)),
        }
    });
}
