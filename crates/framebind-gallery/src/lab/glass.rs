//! The Lab page in the Glass layout: inset groups over the parts and texts of `page.rs`.

use framebind_core::{BuildCx, ElementId, View};
use framebind_widgets::{SPACE, caption, column, list_section, top_bar};

use super::page::{
    frame_section, last_run_line, push_scenes, run_buttons, run_counter, sequence_line,
};
use super::{CAPTION, Run, look, stats_line};
use crate::Gallery;
use crate::layout::{fixed_bar_page, page_bar, scrolling_title_page};

pub(super) fn tree(g: Gallery, run: Run, pushed: bool) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        #[cfg(test)]
        crate::build_counts::bump(crate::build_counts::Tree::LabGlass);
        let (groups, offset) = (groups(g, run), Some(g.lab.offset));
        if pushed {
            fixed_bar_page(page_bar(g, "Lab", true), groups, offset).build(cx)
        } else {
            scrolling_title_page(top_bar("Lab").large(), groups, offset).build(cx)
        }
    }
}

fn groups(g: Gallery, run: Run) -> Vec<Box<dyn View>> {
    let mut parts: Vec<Box<dyn View>> = vec![
        // Lines up with the title, which sits 4 dp further in than the groups.
        Box::new(column((caption(CAPTION),)).padding_xy(SPACE.xs, 0.0)),
        Box::new(list_section(
            "Look",
            (column((look::control(g.lab.looks),)).padding_xy(SPACE.l, SPACE.m),),
        )),
        Box::new(frame_section(g.env.frame_report)),
        Box::new(stats_line(g)),
    ];
    push_scenes(g, &mut parts, Some(Box::new(runs_group(g, run))));
    parts
}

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
