//! The frame statistics line: only the Lab page shows it, and the host formats one only while
//! that page is open.

use accesskit::Action;
use framebind_core::testing;
use framebind_core::{BackEvent, Scene};

use super::super::Phone;
use super::super::accessibility::{act, tree};

use super::{LAB_PAGE, frame_label, lab, scroll_to_top, scroller, shows_chooser};
use crate::scene_set::SceneId;
use crate::tests::gpu_energy::STATS;
use crate::tests::phone;

fn glyph_count(scene: &Scene) -> usize {
    testing::instances(scene).glyphs.len()
}

/// The page scrolled one page down from its top, which shows the statistics line under the
/// Frame rows (it is below the first screen). The line is hidden from accessibility, so a test
/// counts the glyphs that draw it.
fn scrolled_to_the_stats_line() -> Phone {
    let mut p = lab();
    scroll_to_top(&mut p);
    let u = tree(&mut p.app);
    let list = scroller(&u, Action::ScrollDown).expect("the page scrolls");
    assert!(act(&mut p.app, list, Action::ScrollDown));
    p.settle();
    p
}

#[test]
fn lab_page_turns_frame_stats_on_and_off() {
    let mut p = phone();
    assert!(!p.app.shows_frame_stats(), "the home screen shows no line");
    p.open(LAB_PAGE);
    assert!(p.app.shows_frame_stats(), "the lab page shows it");
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    assert!(!p.app.shows_frame_stats(), "popping the lab page ends it");
}

#[test]
fn lab_scene_keeps_frame_stats_on() {
    let mut p = lab();
    let label = frame_label(SceneId::SmallChange, 0);
    super::click(&mut p, &label);
    assert!(!shows_chooser(&mut p), "{label} fills the surface");
    assert!(
        p.app.shows_frame_stats(),
        "the run's report needs the host to write it"
    );
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    assert!(shows_chooser(&mut p));
    assert!(p.app.shows_frame_stats());
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    assert!(!p.app.shows_frame_stats(), "back on the home screen");
}

#[test]
fn lab_stats_line_repaints_the_page() {
    let mut p = scrolled_to_the_stats_line();
    let first = glyph_count(&p.settle());
    assert!(p.frame().is_none(), "idle");
    p.app.set_frame_stats(STATS.to_owned());
    let line = glyph_count(&p.frame().expect("the line repaints"));
    assert_ne!(line, first);
    // The same line again changes nothing.
    p.app.set_frame_stats(STATS.to_owned());
    assert!(p.frame().is_none());
}

#[test]
fn lab_stats_line_starts_as_a_placeholder() {
    let mut p = scrolled_to_the_stats_line();
    let placeholder = glyph_count(&p.settle());
    p.app.set_frame_stats("ui 0.31 ms".to_owned());
    let line = glyph_count(&p.frame().expect("the line repaints"));
    assert_ne!(line, placeholder);
    // An empty line is no line: the placeholder comes back.
    p.app.set_frame_stats(String::new());
    let back = glyph_count(&p.frame().expect("the line repaints"));
    assert_eq!(back, placeholder);
}
