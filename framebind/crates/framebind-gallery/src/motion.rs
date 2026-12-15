//! The Motion page: the three spring presets side by side, and the four tween easings, each
//! started by a button.

use framebind_core::{
    BuildCx, Dimension, Easing, ElementId, LayoutStyle, Signal, SpringConfig, Transform, Tween,
    View, Visual, signal, spring, tween,
};
use framebind_widgets::{
    ColorRole, RADIUS, SPACE, TypeRole, button, card, column, row, scroll_view, text, theme,
};

use crate::{Gallery, card_header, top_bar};

/// How far the spring boxes travel, in dp.
const SPRING_TRAVEL: f32 = 100.0;
/// The spring boxes' and tween dots' side, in dp.
const BOX: f32 = 40.0;
const DOT: f32 = 24.0;
const TWEEN_MS: f32 = 900.0;

/// Runs in the screen's own scope.
pub(crate) fn screen(g: Gallery) -> impl View {
    column((
        top_bar(g, "Motion"),
        scroll_view((column((springs_card(), tweens_card()))
            .gap(SPACE.m)
            .padding(SPACE.l),)),
    ))
    .grow(1.0)
}

fn springs_card() -> impl View {
    let down = signal(false);
    let lane = move |name: &'static str, config: SpringConfig| {
        column((
            text(name)
                .style(TypeRole::Caption)
                .color(ColorRole::OnSurfaceMuted),
            spring_box(spring(
                move || if down.get() { SPRING_TRAVEL } else { 0.0 },
                config,
            )),
        ))
        .gap(SPACE.xs)
        .grow(1.0)
    };
    card((
        card_header("Springs", "same target, three presets"),
        row((
            lane("SNAPPY", SpringConfig::SNAPPY),
            lane("GENTLE", SpringConfig::GENTLE),
            lane("BOUNCY", SpringConfig::BOUNCY),
        ))
        .gap(SPACE.m),
        button("Toggle").on_tap(move || down.set(!down.get_untracked())),
    ))
    .gap(SPACE.s)
}

/// A track `SPRING_TRAVEL + BOX` tall whose box sits `y` dp down.
fn spring_box(y: framebind_core::Animated) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let track = cx.element();
        cx.bind_layout(track, || LayoutStyle {
            height: Dimension::Dp(SPRING_TRAVEL + BOX),
            shrink: 0.0,
            align_items: framebind_core::Align::Start,
            ..LayoutStyle::default()
        });
        cx.bind_transform(track, move || Transform::translate(0.0, y.get()));
        let b = square(cx, BOX, RADIUS.m);
        cx.set_children(track, &[b]);
        track
    }
}

/// A `side` dp square in the primary color.
fn square(cx: &mut BuildCx, side: f32, radius: f32) -> ElementId {
    let dark = cx.env().dark;
    let e = cx.element();
    cx.bind_layout(e, move || LayoutStyle {
        width: Dimension::Dp(side),
        height: Dimension::Dp(side),
        shrink: 0.0,
        ..LayoutStyle::default()
    });
    cx.bind_visual(e, move || {
        Visual::default()
            .background(theme(dark.get()).colors.primary)
            .radii([radius; 4])
    });
    e
}

fn tweens_card() -> impl View {
    let forward = signal(false);
    let lane = move |name: &'static str, easing: Easing| {
        column((
            text(name)
                .style(TypeRole::Caption)
                .color(ColorRole::OnSurfaceMuted),
            tween_track(forward, easing),
        ))
        .gap(SPACE.xs)
    };
    card((
        card_header("Tweens", "900 ms each"),
        lane("Linear", Easing::Linear),
        lane("EaseOut", Easing::EaseOut),
        lane("EaseInOut", Easing::EaseInOut),
        lane("Standard", Easing::Standard),
        button("Run").on_tap(move || forward.set(!forward.get_untracked())),
    ))
    .gap(SPACE.s)
}

/// A full-width track whose dot runs from one end to the other along `easing`.
fn tween_track(forward: Signal<bool>, easing: Easing) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let dark = cx.env().dark;
        let t = tween(
            move || if forward.get() { 1.0 } else { 0.0 },
            Tween::new(TWEEN_MS, easing),
        );
        let track = cx.element();
        cx.bind_layout(track, || LayoutStyle {
            height: Dimension::Dp(DOT),
            shrink: 0.0,
            align_items: framebind_core::Align::Start,
            ..LayoutStyle::default()
        });
        cx.bind_visual(track, move || {
            Visual::default()
                .background(theme(dark.get()).colors.surface_pressed)
                .radii([RADIUS.full; 4])
        });
        let frame = cx.frame_signal(track);
        cx.bind_transform(track, move || {
            let travel = (frame.get().w - DOT).max(0.0);
            Transform::translate(t.get() * travel, 0.0)
        });
        let dot = square(cx, DOT, RADIUS.full);
        cx.set_children(track, &[dot]);
        track
    }
}
