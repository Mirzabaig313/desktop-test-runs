//! The Lab page, the Glass tree: the large title in the content (a tab root) or the standard bar
//! with Back (pushed from a row), the caption under the title, then inset groups: "Look" (the
//! segmented control), "Frame" (the report's numbers as rows with values) with the host's
//! statistics line under it, one group for each scene with its frames as rows, the calibration
//! scenes in one group, and "Runs" (the two run buttons, the run's counter, the last run's line
//! and the last S6 sequence's line).
//!
//! It is a view only: the groups, rows and lines are the Soft tree's parts in `page.rs` and the
//! texts and handlers of `lab/mod.rs`, over the one run the page's root makes and the gallery's
//! [`LabState`](super::LabState), so a run's result shows in both trees.

use framebind_core::{BuildCx, ElementId, View};
use framebind_widgets::{SPACE, caption, column, list_section, scroll_view, top_bar};

use super::page::{
    calibration_section, footer, frame_section, last_run_line, run_buttons, run_counter,
    scene_section, sequence_line,
};
use super::{BACK_FOOTER, CAPTION, Run, S1_FOOTER, look, stats_line};
use crate::Gallery;
use crate::home::room_below;
use crate::scene_set::SceneId;
use crate::section::page_bar;

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    /// How many times this thread built the Glass Lab page.
    static BUILDS: Cell<u32> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn builds() -> u32 {
    BUILDS.with(Cell::get)
}

/// The Glass Lab page over `run`: a tab's root, or pushed from a row when `pushed`.
pub(super) fn tree(g: Gallery, run: Run, pushed: bool) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        #[cfg(test)]
        BUILDS.with(|builds| builds.set(builds.get() + 1));
        let groups = column(groups(g, run)).gap(SPACE.m).padding_xy(SPACE.l, 0.0);
        let content: Box<dyn View> = if pushed {
            Box::new(groups)
        } else {
            Box::new(column((top_bar("Lab").large(), groups)))
        };
        let scroll = scroll_view((content,)).offset(g.lab.offset).under_bars();
        if pushed {
            column((page_bar(g, "Lab", true), scroll))
                .grow(1.0)
                .build(cx)
        } else {
            column((scroll,)).grow(1.0).build(cx)
        }
    }
}

/// What the scroll view holds under the title, top to bottom.
fn groups(g: Gallery, run: Run) -> Vec<Box<dyn View>> {
    let mut parts: Vec<Box<dyn View>> = vec![
        // In line with the title, which sits 4 dp further in than the groups.
        Box::new(column((caption(CAPTION),)).padding_xy(SPACE.xs, 0.0)),
        Box::new(list_section(
            "Look",
            (column((look::control(g.lab.looks),)).padding_xy(SPACE.l, SPACE.m),),
        )),
        Box::new(frame_section(g.env.frame_report)),
        Box::new(stats_line(g)),
    ];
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
    parts.push(Box::new(runs_group(g, run)));
    parts.push(Box::new(footer(BACK_FOOTER)));
    parts.push(Box::new(room_below()));
    parts
}

/// The runs: the two buttons, the 20-frame run's counter, the last run on the whole surface and
/// the last S6 sequence.
fn runs_group(g: Gallery, run: Run) -> impl View {
    list_section(
        "Runs",
        (column((
            run_buttons(g, run),
            run_counter(run),
            last_run_line(g),
            sequence_line(g),
        ))
        .gap(SPACE.s)
        .padding_xy(SPACE.l, SPACE.m),),
    )
}
