//! The Lab page's Soft tree, and the parts that the Glass tree (`glass.rs`) shares with it.

use framebind_core::{FrameReport, Signal, View};
use framebind_widgets::{
    ButtonVariant, ListRow, SPACE, TypeRole, button, caption, card, column, divider, list_row,
    list_section, row, text,
};

use super::glass;
use super::look::{self, LookSwitch};
use super::{
    BACK_FOOTER, CAPTION, Choice, RUN_FRAMES, Run, S1_FOOTER, choose, cost_counts, frame_label,
    last_run_text, last_sequence_text, missing_step, ms, new_run, overdraw_text, sequence_label,
    show_stats_while_open, start, stats_line, times,
};
use crate::Gallery;
use crate::home::room_below;
use crate::layout::{by_layout, page_bar, page_scroll};
use crate::scene_set::SceneId;
use crate::section::section;

/// The page as a tab's root, with the large title.
pub(crate) fn screen(g: Gallery) -> impl View {
    page(g, false)
}

/// The page pushed over another one, with Back in its bar.
pub(crate) fn pushed(g: Gallery) -> impl View {
    page(g, true)
}

/// The run is made here, in the screen's scope, so it outlives a layout switch.
fn page(g: Gallery, pushed: bool) -> impl View {
    let run = new_run(RUN_FRAMES, g.env.frame_report, |_| {});
    show_stats_while_open(g);
    by_layout(
        g,
        move |g| soft_tree(g, run, pushed),
        move |g| glass::tree(g, run, pushed),
    )
}

fn soft_tree(g: Gallery, run: Run, pushed: bool) -> impl View {
    let page = column((
        page_bar(g, "Lab", pushed),
        fixed_lines(g),
        divider(),
        page_scroll(body(g, run), Some(g.lab.offset)),
    ))
    .grow(1.0);
    #[cfg(test)]
    let page = crate::build_counts::counted(crate::build_counts::Tree::Lab, page);
    page
}

fn body(g: Gallery, run: Run) -> Vec<Box<dyn View>> {
    let report = g.env.frame_report;
    let mut parts: Vec<Box<dyn View>> = vec![
        Box::new(look_card(g.lab.looks)),
        Box::new(section("Runs", None, runs_card(g, run))),
        Box::new(frame_section(report)),
        Box::new(stats_line(g)),
    ];
    push_scenes(g, &mut parts, None);
    parts
}

/// Adds a group for each scene, the calibration scenes, `runs` if given, and the footers.
pub(super) fn push_scenes(g: Gallery, parts: &mut Vec<Box<dyn View>>, runs: Option<Box<dyn View>>) {
    for id in SceneId::ALL {
        if matches!(id, SceneId::Calibration(_)) {
            continue;
        }
        parts.push(Box::new(scene_section(g, id)));
        if id == SceneId::List {
            parts.push(Box::new(footer(S1_FOOTER)));
        }
    }
    parts.push(Box::new(calibration_section(g)));
    parts.extend(runs);
    parts.push(Box::new(footer(BACK_FOOTER)));
    parts.push(Box::new(room_below()));
}

/// The caption and the last run's numbers, which stay above the scroll view. They line up with the
/// title, 4 dp further in than a card.
fn fixed_lines(g: Gallery) -> impl View {
    column((caption(CAPTION), last_run_line(g)))
        .gap(SPACE.xs)
        .padding_xy(SPACE.l + SPACE.xs, SPACE.xs)
}

fn look_card(looks: LookSwitch) -> impl View {
    card((text("Look").style(TypeRole::Label), look::control(looks))).gap(SPACE.m)
}

pub(super) fn last_run_line(g: Gallery) -> impl View {
    let last = g.lab.last_run;
    text(move || last.with(last_run_text)).style(TypeRole::Caption)
}

fn runs_card(g: Gallery, run: Run) -> impl View {
    card((
        run_buttons(g, run),
        run_counter(run),
        divider(),
        sequence_line(g),
    ))
    .gap(SPACE.s)
}

pub(super) fn run_buttons(g: Gallery, run: Run) -> impl View {
    row((
        button(format!("Run {RUN_FRAMES} frames")).on_tap(move || start(run)),
        button(sequence_label())
            .variant(ButtonVariant::Tonal)
            .on_tap(move || choose(g, Choice::s6_sequence())),
    ))
    .wrap()
    .gap(SPACE.s)
}

pub(super) fn run_counter(run: Run) -> impl View {
    text(move || format!("Frames run: {} of {RUN_FRAMES}", run.done.get())).style(TypeRole::Label)
}

pub(super) fn sequence_line(g: Gallery) -> impl View {
    let sequence = g.lab.sequence;
    caption(move || sequence.with(last_sequence_text))
}

/// The report's times, and what the scene cost.
pub(super) fn frame_section(report: Signal<Option<FrameReport>>) -> impl View {
    let time = move |title: &'static str, index: usize| {
        list_row(title).value(move || report.with(|r| format!("{} ms", ms(times(r)[index]))))
    };
    list_section(
        "Frame",
        (
            time("UI thread", 0),
            time("Render", 1),
            time("GPU", 2),
            time("Replay median", 3),
            list_row("Cost")
                .subtitle(move || report.with(cost_counts))
                .value(move || report.with(overdraw_text)),
        ),
    )
}

pub(super) fn scene_section(g: Gallery, id: SceneId) -> impl View {
    let frames = id.frames().len();
    let rows: Vec<ListRow> = (0..frames)
        .map(|frame| frame_row(g, Choice::of(id, frame), frame_title(id, frame)))
        .collect();
    let count = match frames {
        1 => "1 frame".to_owned(),
        n => format!("{n} frames"),
    };
    list_section(id.name(), rows).count(count)
}

pub(super) fn calibration_section(g: Gallery) -> impl View {
    let rows: Vec<ListRow> = calibration_scenes()
        .map(|id| {
            let title = id.name().strip_prefix("Calibration: ").unwrap_or(id.name());
            frame_row(g, Choice::of(id, 0), title)
        })
        .collect();
    let count = format!("{} scenes", rows.len());
    list_section("Calibration", rows).count(count)
}

fn calibration_scenes() -> impl Iterator<Item = SceneId> {
    SceneId::ALL
        .into_iter()
        .filter(|id| matches!(id, SceneId::Calibration(_)))
}

fn frame_title(id: SceneId, frame: usize) -> &'static str {
    id.frames()[frame].name
}

/// A row that shows the frame `c`, with a note when it lacks a step of the host.
fn frame_row(g: Gallery, c: Choice, title: &'static str) -> ListRow {
    let row = list_row(title)
        .chevron()
        .label(frame_label(c))
        .on_tap(move || choose(g, c));
    match missing_step(c) {
        Some(note) => row.subtitle(note),
        None => row,
    }
}

pub(super) fn footer(content: &'static str) -> impl View {
    column((caption(content),)).padding_xy(SPACE.xs, 0.0)
}
