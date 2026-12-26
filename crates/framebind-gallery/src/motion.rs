//! The Motion page: the three spring presets side by side, and the four tween easings, each
//! started by a button; then a card for each helper of `framebind-motion` on its defaults: a
//! panel that "Show" shows and hides, three panels that "Next" fades between, and a text that
//! "Grow" makes long and short again. A line under the first and the last shows what lies below
//! moving along.

use framebind_core::{
    Align, BuildCx, Dimension, Easing, ElementId, IconData, LayoutStyle, Signal, SpringConfig,
    Transform, Tween, View, Visual, signal, spring, tween,
};
use framebind_motion::{animated_show, animated_size, cross_fade};
use framebind_widgets::{
    Children, ColorRole, Flex, RADIUS, SPACE, TypeRole, button, caption, card, column,
    default_theme, icon, icons, row, scroll_view, text,
};

use crate::{Gallery, card_header, top_bar};

/// How far the spring boxes travel, in dp.
const SPRING_TRAVEL: f32 = 100.0;
/// The spring boxes' and tween dots' side, in dp.
const BOX: f32 = 40.0;
const DOT: f32 = 24.0;
const TWEEN_MS: u32 = 900;

/// What "Show" shows: a panel's title and its line.
pub(crate) const DETAILS: (&str, &str) = ("Trip details", "Two tickets and a map");

/// The panels "Next" goes round: an icon, the title and its line.
pub(crate) const PANELS: [(IconData, &str, &str); 3] = [
    (icons::SUN, "Morning", "Water the plants"),
    (icons::STAR, "Evening", "Call the library"),
    (icons::MOON, "Night", "Set the alarm"),
];

/// The text "Grow" makes long, and short again.
pub(crate) const SHORT_TEXT: &str = "One short line.";
pub(crate) const LONG_TEXT: &str = "One short line, then more words than fit beside it: the text \
     wraps onto a second line and a third, and the panel around it takes the height it needs.";

/// Runs in the screen's own scope.
pub(crate) fn screen(g: Gallery) -> impl View {
    column((
        top_bar(g, "Motion"),
        scroll_view((column((
            springs_card(),
            tweens_card(),
            show_card(),
            cross_fade_card(),
            size_card(),
        ))
        .gap(SPACE.m)
        .padding(SPACE.l),))
        .under_bars(),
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
            align_items: Align::Start,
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
            .background(default_theme(dark.get()).colors.primary)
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
            align_items: Align::Start,
            ..LayoutStyle::default()
        });
        cx.bind_visual(track, move || {
            Visual::default()
                .background(default_theme(dark.get()).colors.surface_pressed)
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

/// A box in the panel fill, for what a helper moves.
fn panel<C: Children + 'static>(content: C) -> Flex {
    column(content)
        .gap(SPACE.xs)
        .padding(SPACE.m)
        .radius(RADIUS.m)
        .background(ColorRole::Fill)
}

/// A panel that "Show" shows and hides. The line below it moves along, and so does the next card.
/// The button is above what moves, so it stays under the finger.
fn show_card() -> impl View {
    let shown = signal(false);
    // Its own space above and below, inside the part that grows: a gap of the column's would
    // come and go at once.
    let details = || {
        column((panel((
            text(DETAILS.0).style(TypeRole::Label),
            caption(DETAILS.1),
        )),))
        .padding_xy(0.0, SPACE.xs)
    };
    card((
        card_header("Show and hide", "fade and height"),
        button("Show")
            .on_tap(move || shown.set(!shown.get_untracked()))
            .selected(move || shown.get()),
        column((
            animated_show(move || shown.get(), details),
            caption("The line below the panel"),
        )),
    ))
    .gap(SPACE.s)
}

/// One of three panels, the next one fading in over the last.
fn cross_fade_card() -> impl View {
    let current = signal(0_usize);
    card((
        card_header("Cross-fade", move || {
            format!("panel {} of {}", current.get() + 1, PANELS.len())
        }),
        button("Next").on_tap(move || current.set((current.get_untracked() + 1) % PANELS.len())),
        cross_fade(
            move || current.get(),
            |index| {
                let (image, title, line) = PANELS[index];
                panel((row((
                    icon(image).color(ColorRole::Primary),
                    column((text(title).style(TypeRole::Label), caption(line))).gap(SPACE.xs),
                ))
                .align(Align::Center)
                .gap(SPACE.m),))
            },
        ),
    ))
    .gap(SPACE.s)
}

/// A text that "Grow" makes long and short again, in a panel that moves to its new height.
fn size_card() -> impl View {
    let long = signal(false);
    let words = move || if long.get() { LONG_TEXT } else { SHORT_TEXT }.to_owned();
    card((
        card_header("Animated size", "follows the text"),
        button("Grow")
            .on_tap(move || long.set(!long.get_untracked()))
            .selected(move || long.get()),
        animated_size(panel((text(words),))),
        caption("The line below the text"),
    ))
    .gap(SPACE.s)
}
