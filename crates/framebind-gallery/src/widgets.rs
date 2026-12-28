//! The Widgets page: a card for each widget, with controls to try it.
//!
//! The page is a `scaffold`: the bar stays while the cards scroll, and the dialogs are overlays, so
//! their scrim covers the page.

use framebind_core::{Align, LiveRegion, Signal, View, inherited, provide, signal};
use framebind_widgets::{
    ButtonVariant, ColorRole, DialogMotion, NoticeTone, RADIUS, SPACE, TypeRole, button, caption,
    card, column, dialog, empty_state, icon, icon_button, icons, labelled, notice, progress_bar,
    row, scaffold, segment, segmented, show_snackbar, show_when, snackbar, spinner, text,
};

use framebind_widget_pack_example::{MAX_STRENGTH, device_badge, sparkline, strength_meter};

use crate::{Gallery, card_header, control_states, top_bar};

const STEP: f32 = 0.25;

pub(crate) fn screen(g: Gallery) -> impl View {
    let open = signal(false);
    let island_open = signal(false);
    scaffold((
        icons_card(),
        progress_card(),
        dialog_card(open, island_open),
        snackbar_card(),
        text_card(),
        // Grouped, since a tuple holds at most twelve children.
        column((empty_card(), notice_card())).gap(SPACE.m),
        outside_card(),
        segmented_card(),
        buttons_card(g),
        type_card(),
        column((control_states::section(), shared_value_card())).gap(SPACE.m),
    ))
    .top_bar(top_bar(g, "Widgets"))
    .scroll()
    .overlay(sample_dialog(open, DialogMotion::Platform))
    .overlay(sample_dialog(island_open, DialogMotion::Island))
    .snackbars()
}

fn sample_dialog(open: Signal<bool>, motion: DialogMotion) -> impl View {
    dialog(
        open,
        "Delete note?",
        text("This is a sample: Delete only shows a snackbar, and nothing is deleted."),
    )
    .motion(motion)
    .button("Cancel", || {})
    .button("Delete", || {
        snackbar("Note deleted")
            .button("Undo", || show_snackbar("Note restored"))
            .show();
    })
}

/// A tap names the variant in the header.
fn buttons_card(g: Gallery) -> impl View {
    let last = g.last_sample;
    let sample = move |name: &'static str, variant: ButtonVariant| {
        button(name).variant(variant).on_tap(move || last.set(name))
    };
    card((
        card_header("Buttons", move || format!("tapped: {}", last.get())),
        row((
            sample("Filled", ButtonVariant::Filled),
            sample("Tonal", ButtonVariant::Tonal),
            sample("Text", ButtonVariant::Plain),
        ))
        .gap(SPACE.s),
    ))
    .gap(SPACE.s)
}

fn type_card() -> impl View {
    card((
        text("Title 22").style(TypeRole::Title),
        text("Headline 18").style(TypeRole::Headline),
        text(
            "Body 16: a longer sentence wraps onto the next line when it reaches the edge of \
             the card, and breaks only between words.",
        )
        .style(TypeRole::Body),
        text("Label 14").style(TypeRole::Label),
        text(
            "Caption 12, cut to one line: whatever does not fit at the end of this line is \
             replaced with an ellipsis.",
        )
        .style(TypeRole::Caption)
        .color(ColorRole::OnSurfaceMuted)
        .max_lines(1),
    ))
    .gap(SPACE.xs)
}

fn segmented_card() -> impl View {
    const SPANS: [&str; 3] = ["Day", "Week", "Month"];
    let span = signal(1_usize);
    let kind = signal(0_usize);
    card((
        card_header("Segmented control", move || {
            format!("chosen: {}", SPANS[span.get().min(SPANS.len() - 1)])
        }),
        segmented(SPANS.map(segment))
            .selected(move || span.get())
            .on_change(move |i| span.set(i))
            .label("Span"),
        segmented([
            segment("Light").icon(icons::SUN),
            segment("Dark").icon(icons::MOON),
            segment("Settings").icon(icons::SETTINGS).icon_only(),
        ])
        .selected(move || kind.get())
        .on_change(move |i| kind.set(i))
        .label("Mode"),
    ))
    .gap(SPACE.s)
}

fn icons_card() -> impl View {
    let taps = signal(0_u32);
    let tap = move || taps.set(taps.get_untracked().saturating_add(1));
    card((
        card_header("Icons", move || format!("buttons tapped: {}", taps.get())),
        row((
            icon(icons::STAR).label("Star"),
            icon(icons::INFO).color(ColorRole::Primary),
            icon_button(icons::PLUS, "Add").on_tap(tap),
            icon_button(icons::PENCIL, "Edit")
                .variant(ButtonVariant::Tonal)
                .on_tap(tap),
            icon_button(icons::TRASH, "Delete")
                .variant(ButtonVariant::Filled)
                .on_tap(tap),
        ))
        .align(Align::Center)
        .wrap()
        .gap(SPACE.s),
    ))
    .gap(SPACE.s)
}

/// "Step" adds a quarter, and starts over when full. "Unknown" makes the bar indeterminate.
fn progress_card() -> impl View {
    let value = signal(Some(0.0_f32));
    let spinning = signal(false);
    let percent = move || match value.get() {
        Some(v) => format!("{:.0}%", v * 100.0),
        None => "unknown".to_owned(),
    };
    card((
        card_header("Progress", percent),
        progress_bar(move || value.get()).label("Sample progress"),
        show_when(move || spinning.get(), || spinner().text("Loading…")),
        row((
            button("Spinner")
                .variant(ButtonVariant::Tonal)
                .on_tap(move || spinning.set(!spinning.get_untracked()))
                .selected(move || spinning.get()),
            button("Step")
                .variant(ButtonVariant::Tonal)
                .on_tap(move || {
                    let next = match value.get_untracked() {
                        Some(v) if v < 1.0 => (v + STEP).min(1.0),
                        _ => 0.0,
                    };
                    value.set(Some(next));
                }),
            button("Unknown")
                .variant(ButtonVariant::Tonal)
                .on_tap(move || value.set(None)),
        ))
        .wrap()
        .gap(SPACE.s),
    ))
    .gap(SPACE.m)
}

fn dialog_card(open: Signal<bool>, island_open: Signal<bool>) -> impl View {
    card((
        card_header("Dialog", "modal, Back closes it"),
        row((
            button("Open dialog")
                .variant(ButtonVariant::Tonal)
                .on_tap(move || open.set(true)),
            button("Open island dialog")
                .variant(ButtonVariant::Tonal)
                .on_tap(move || island_open.set(true)),
        ))
        .wrap()
        .gap(SPACE.s),
    ))
    .gap(SPACE.s)
}

fn snackbar_card() -> impl View {
    card((
        card_header("Snackbar", "4 s, or 10 s with an action"),
        row((
            button("Show snackbar")
                .variant(ButtonVariant::Tonal)
                .on_tap(|| show_snackbar("Saved")),
            button("With action")
                .variant(ButtonVariant::Tonal)
                .on_tap(|| {
                    snackbar("Archived")
                        .button("Undo", || show_snackbar("Unarchived"))
                        .show();
                }),
        ))
        .wrap()
        .gap(SPACE.s),
    ))
    .gap(SPACE.s)
}

fn text_card() -> impl View {
    let saves = signal(0_u32);
    let status = move || match saves.get() {
        0 => "Not saved yet".to_owned(),
        1 => "Saved 1 time".to_owned(),
        n => format!("Saved {n} times"),
    };
    card((
        card_header("Text", "live, caption, labelled"),
        text(status).live(LiveRegion::Polite),
        caption("The status above is a live text."),
        labelled("Last saved", text("Never")),
        button("Save")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || saves.set(saves.get_untracked().saturating_add(1))),
    ))
    .gap(SPACE.s)
}

fn empty_card() -> impl View {
    let adds = signal(0_u32);
    card((
        card_header("Empty state", move || {
            format!("button tapped: {}", adds.get())
        }),
        empty_state("No notes yet")
            .icon(icons::PLUS)
            .message("Notes you add show up here.")
            .button("Add note", move || {
                adds.set(adds.get_untracked().saturating_add(1))
            }),
    ))
    .gap(SPACE.s)
}

fn notice_card() -> impl View {
    let retries = signal(0_u32);
    card((
        card_header("Notice", move || {
            format!("button tapped: {}", retries.get())
        }),
        notice("Notes sync when this phone is online."),
        notice("The server did not answer. Your notes stay on this phone.")
            .tone(NoticeTone::Danger)
            .button("Try again", move || {
                retries.set(retries.get_untracked().saturating_add(1))
            }),
    ))
    .gap(SPACE.s)
}

const SAMPLE_SERIES: [f32; 7] = [3.0, 5.0, 4.0, 8.0, 6.0, 9.0, 7.0];

/// Widgets of a crate outside the framework. The badge asks the demo plugin for the device.
fn outside_card() -> impl View {
    let score = signal(2_u8);
    card((
        card_header("From an outside crate", "framebind-widget-pack-example"),
        strength_meter(move || score.get()),
        button("Stronger")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || {
                let s = score.get_untracked();
                score.set(if s < MAX_STRENGTH { s + 1 } else { 0 });
            }),
        sparkline(|| SAMPLE_SERIES.to_vec()).label("Sample trend"),
        device_badge(),
    ))
    .gap(SPACE.s)
}

/// A type of its own, because `inherited` finds a value by its type.
struct SharedValue(Signal<u32>);

/// Two panels that each `provide` a value of the same type. "Change first" changes only the first.
fn shared_value_card() -> impl View {
    let (first, second) = (signal(1_u32), signal(10_u32));
    card((
        card_header("Shared value", "one for each panel"),
        row((
            provide(SharedValue(first), || value_panel("First panel")),
            provide(SharedValue(second), || value_panel("Second panel")),
        ))
        .gap(SPACE.s),
        button("Change first")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || first.set(first.get_untracked().saturating_add(1))),
    ))
    .gap(SPACE.s)
}

/// A panel that is not given its value.
fn value_panel(name: &'static str) -> impl View {
    column((caption(name), inherited_value()))
        .gap(SPACE.xs)
        .padding(SPACE.m)
        .radius(RADIUS.m)
        .background(ColorRole::Fill)
        .grow(1.0)
}

/// Reads the value of the panel it is in.
fn inherited_value() -> impl View {
    let value = inherited::<SharedValue>().map(|shared| shared.0);
    text(move || match value {
        Some(value) => format!("Value {}", value.get()),
        None => "No value".to_owned(),
    })
}
