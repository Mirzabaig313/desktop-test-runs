//! The Lab page as its Soft tree draws it: sections, the Frame rows with the report's numbers,
//! the frame rows that open the frames, and the caption and the last run's line that stay in view
//! while the page scrolls.

use accesskit::{Role, TreeUpdate};
use framebind_core::Rgba;
use framebind_core::testing::AppCounts;
use framebind_widgets::set_look;

use super::super::home_page::filled_with;
use super::super::{FRAME_NS, Phone, SCALE};
use super::{
    frame_label, full_report, holding, lab, leave, list_pages, one, press_role, scroll_to_top,
};
use crate::build_counts::{Tree, count};
use crate::lab::Choice;
use crate::scene_set::{Calibration, SceneId};

/// The trees of the page from its top to its end.
fn trees_from_top(p: &mut Phone) -> Vec<TreeUpdate> {
    scroll_to_top(p);
    list_pages(p)
}

/// The set size of the list named `name`, from the first tree that has it.
fn list_size(trees: &[TreeUpdate], name: &str) -> Option<usize> {
    trees.iter().find_map(|u| {
        u.nodes
            .iter()
            .find(|(_, n)| n.role() == Role::List && n.label() == Some(name))
            .and_then(|(_, n)| n.size_of_set())
    })
}

/// The value a service reads from the row named `title`, from the first tree that has it.
fn row_value(trees: &[TreeUpdate], title: &str) -> Option<String> {
    trees.iter().find_map(|u| {
        u.nodes
            .iter()
            .find(|(_, n)| n.role() == Role::ListItem && n.label() == Some(title))
            .map(|(_, n)| n.value().unwrap_or_default().to_owned())
    })
}

/// The Frame rows' values, in order: UI thread, Render, GPU, Replay median and Cost.
fn frame_values(p: &mut Phone) -> Vec<String> {
    let trees = trees_from_top(p);
    ["UI thread", "Render", "GPU", "Replay median", "Cost"]
        .map(|title| row_value(&trees, title).unwrap_or_else(|| format!("no row {title}")))
        .to_vec()
}

#[test]
fn lab_page_reads_as_its_sections() {
    let mut p = lab();
    let trees = trees_from_top(&mut p);
    // Each section is one list, named by its label, with a row for each of its items.
    assert_eq!(list_size(&trees, "Frame"), Some(5));
    for id in SceneId::ALL {
        if matches!(id, SceneId::Calibration(_)) {
            continue;
        }
        assert_eq!(
            list_size(&trees, id.name()),
            Some(id.frames().len()),
            "{id:?}"
        );
    }
    assert_eq!(list_size(&trees, "Calibration"), Some(9));
    for name in ["Runs", "Frame", "Calibration", "S1 List"] {
        // The visible label is hidden, so the section is read once.
        for u in &trees {
            let again = u
                .nodes
                .iter()
                .filter(|(_, n)| matches!(n.role(), Role::Label | Role::Heading))
                .filter(|(_, n)| n.label() == Some(name) || n.value() == Some(name))
                .count();
            assert_eq!(again, 0, "{name} is read once");
        }
    }
    assert!(
        trees.iter().any(|u| u
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::GenericContainer && n.label() == Some("Runs"))),
        "the runs are a group"
    );
    // The title is the page's one heading, and the footers say what they used to say in the
    // caption.
    one(&trees[0], Role::Heading, "Lab");
    for footer in ["S1 opens the List page", "After Back the list slides in"] {
        let seen: usize = trees.iter().map(|u| holding(u, footer).len()).sum();
        assert!(seen >= 1, "the footer {footer:?} shows");
    }
}

/// The Frame rows' values, as the two report lines were before: dashes until the host sends a
/// report, then its numbers, with a missing GPU time or replay median staying a dash.
#[test]
fn the_page_shows_report_numbers_or_dashes() {
    let mut p = lab();
    assert_eq!(
        frame_values(&mut p),
        [
            "-- ms",
            "-- ms",
            "-- ms",
            "-- ms",
            "-- instances · -- batches · -- draws, overdraw --"
        ]
    );
    p.app.set_frame_report(full_report());
    p.settle();
    assert_eq!(
        frame_values(&mut p),
        [
            "0.31 ms",
            "0.12 ms",
            "0.09 ms",
            "0.20 ms",
            "12 instances · 3 batches · 3 draws, overdraw 2.50"
        ]
    );
    // A report with no GPU time and no replay: those two stay dashes.
    let mut partial = full_report();
    partial.gpu_ns = None;
    partial.replay_median_ns = None;
    p.app.set_frame_report(partial);
    p.settle();
    assert_eq!(
        frame_values(&mut p)[..4],
        ["0.31 ms", "0.12 ms", "-- ms", "-- ms"]
    );
}

#[test]
fn frame_rows_open_their_frames() {
    let mut p = lab();
    let mut offsets = Vec::new();
    for id in SceneId::ALL {
        for frame in 0..id.frames().len() {
            let label = frame_label(id, frame);
            press_role(&mut p, &label, &[Role::ListItem]);
            p.settle();
            if id == SceneId::List {
                // S1 is the List page pushed on the navigator, so no frame fills the surface;
                // its frames differ in the rows that show.
                assert_eq!(p.app.update(|| p.g.lab.shown()), None, "{label}");
                assert_eq!(p.depth(), 3, "{label}: the List page is pushed");
                offsets.push(p.app.update(|| p.g.lab.list_offset()));
            } else {
                let shown = p.app.update(|| p.g.lab.shown());
                assert_eq!(shown, Some(Choice::of(id, frame)), "{label}");
            }
            leave(&mut p, id, frame);
        }
    }
    // S1's three frames set the List page's offset: the top, a far row, and one px further.
    assert_eq!(offsets.len(), 3);
    assert_eq!(offsets[0], 0.0, "top");
    assert!(offsets[1] > 1_000.0, "scrolled: {offsets:?}");
    assert!(
        (offsets[2] - offsets[1] - 1.0 / SCALE).abs() < 0.02, // an f32 at 68,000 steps by 0.008
        "1 px down: {offsets:?}"
    );
}

#[test]
fn the_calibration_scenes_share_one_list() {
    let mut p = lab();
    let trees = trees_from_top(&mut p);
    assert_eq!(list_size(&trees, "Calibration"), Some(9));
    for c in Calibration::ALL {
        let label = frame_label(SceneId::Calibration(c), 0);
        let seen = trees.iter().any(|u| {
            u.nodes
                .iter()
                .any(|(_, n)| n.role() == Role::ListItem && n.label() == Some(&label))
        });
        assert!(seen, "{label} is a row");
    }
}

#[test]
fn caption_and_last_run_stay_in_view() {
    let mut p = lab();
    let trees = trees_from_top(&mut p);
    assert!(trees.len() > 2, "the page scrolls");
    for (n, u) in trees.iter().enumerate() {
        assert_eq!(holding(u, "Choose a frame").len(), 1, "caption at {n}");
        assert_eq!(holding(u, "No run yet").len(), 1, "last run at {n}");
    }
    // The runs sit in the scroll view: the last page does not hold them.
    let end = trees.last().expect("a page");
    assert!(holding(end, "Frames run").is_empty(), "scrolled away");
    let first = &trees[0];
    assert_eq!(holding(first, "Frames run").len(), 1, "at the top");
}

#[test]
fn lab_page_builds_once_across_a_look_change() {
    let mut p = lab();
    let (builds, elements) = (count(Tree::Lab), AppCounts::of(&p.app).live_elements);
    for fill in [Rgba(200, 40, 40, 255), Rgba(30, 90, 220, 255)] {
        p.app.update(|| set_look(filled_with(fill)));
        p.settle();
    }
    p.app.set_system_dark(true);
    p.settle();
    assert_eq!(count(Tree::Lab), builds, "the page is built once");
    assert_eq!(
        AppCounts::of(&p.app).live_elements,
        elements,
        "no element made"
    );
}

#[test]
fn lab_page_at_rest_wants_no_frame() {
    let mut p = lab();
    p.settle();
    for _ in 0..3 {
        p.now += FRAME_NS;
        assert!(p.app.frame(p.now).is_none(), "no frame at rest");
    }
    assert_eq!(p.app.next_deadline_ns(), None, "no timer at rest");
}
