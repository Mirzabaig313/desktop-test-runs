//! The Gestures page: a tap counter, a long-press target, and a card that springs back after a
//! drag.
//!
//! A screen reader or a keyboard cannot hold or drag, so activating the target counts as a hold,
//! and activating the card moves it to the centre.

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

use crate::{Gallery, card_header, hide_from_readers, top_bar};

/// How long "long-pressed" shows, in ms.
const HELD_MS: u32 = 1_000;

/// A release velocity in dp/s, held to the fling's `max_speed` in the same direction. A coordinate
/// that is not finite is 0.
pub(crate) fn release_velocity(vx: f32, vy: f32, fling: FlingConfig) -> (f32, f32) {
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let (vx, vy) = (finite(vx), finite(vy));
    let max = f64::from(fling.checked().max_speed);
    // In f64, where the square of `f32::MAX` is finite.
    let speed = f64::from(vx).hypot(f64::from(vy));
    if speed > max {
        let k = max / speed;
        ((f64::from(vx) * k) as f32, (f64::from(vy) * k) as f32)
    } else {
        (vx, vy)
    }
}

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
            // Named, since Title type would make the text a heading.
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

fn long_press_card() -> impl View {
    card((
        card_header("Long press", "hold for half a second"),
        long_press_target(),
    ))
    .gap(SPACE.s)
}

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
        // `after` in a handler belongs to the scope that registered it, so popping the page cancels
        // it.
        let hold = Rc::new(move || {
            held.set(true);
            if let Some(old) = timer.take() {
                old.cancel();
            }
            timer.set(Some(after(HELD_MS, move || held.set(false))));
        });
        let h = Rc::clone(&hold);
        cx.on_long_press(e, move || h());
        cx.on_activate(e, move || hold());
        // The label is live, so a screen reader hears the hold take effect.
        cx.bind_semantics(e, move || Semantics {
            role: Role::Button,
            label: Some(held_line(held.get()).to_owned()),
            live: LiveRegion::Polite,
            ..Semantics::default()
        });
        hide_from_readers(cx, line);
        e
    }
}

/// `view`, hidden from screen readers because its parent's name covers it.
fn unread(view: impl View + 'static) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = view.build(cx);
        hide_from_readers(cx, e);
        e
    }
}

/// A card that follows the finger and springs back when released.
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
            // No speed left over from an earlier bounce.
            x.set_velocity(0.0);
            y.set_velocity(0.0);
        };
        centre_on_activate(cx, (area, c), follow, target);
        follow_drags(cx, c, (x, y), target, follow);
        area
    }
}

/// Activating the card puts it in the middle of its area, from where it springs back.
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
    cx.bind_semantics(c, || Semantics {
        role: Role::Button,
        label: Some("Draggable card. Activate to move to centre".to_owned()),
        ..Semantics::default()
    });
}

fn follow_drags(
    cx: &mut BuildCx,
    c: ElementId,
    (x, y): (Animated, Animated),
    target: Signal<(f32, f32)>,
    follow: impl Fn((f32, f32)) + 'static,
) {
    let fling = cx.env().fling;
    // Where the card would be with the finger at the point it touched down.
    let base = Cell::new((0.0_f32, 0.0_f32));
    cx.on_pan(c, Axis::Both, move |e: PanEvent| {
        if !(e.dx.is_finite() && e.dy.is_finite()) {
            return;
        }
        match e.phase {
            PanPhase::Start => {
                // Grabbed where it is, so it does not jump by the touch slop.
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
            // `Cancel`, or a phase added later.
            _ => target.set((0.0, 0.0)),
        }
    });
}
