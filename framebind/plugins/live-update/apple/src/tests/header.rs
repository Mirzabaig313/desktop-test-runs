//! `include/framebind_live_activity.h`, which the app's Swift code implements, against the Rust
//! side that calls it: its functions and its numbers. `shim`'s tests hold the layout.

use crate::activity::{
    ACCESS_OFF, ACCESS_ON, ANSWER_DONE, ANSWER_OUT_OF_TIME, ANSWER_REMOVED, ANSWER_UNAVAILABLE,
    PROGRESS_DETERMINATE, PROGRESS_INDETERMINATE, PROGRESS_JOURNEY, PROGRESS_NONE,
};
use crate::surface::MAX_SHIM_WAIT_MS;

const HEADER: &str = include_str!("../../include/framebind_live_activity.h");
const SHIM: &str = include_str!("../shim/mod.rs");

#[test]
fn the_header_has_the_same_numbers() {
    let numbers: Vec<(&str, i32)> = HEADER
        .lines()
        .filter_map(|line| line.strip_prefix("#define FRAMEBIND_LIVE_"))
        .filter(|line| {
            ["ACCESS_", "ANSWER_", "PROGRESS_"]
                .iter()
                .any(|of| line.starts_with(of))
        })
        .filter_map(|line| line.split_once(' '))
        .map(|(name, number)| (name, number.parse().expect("a number")))
        .collect();
    let expected = [
        ("ACCESS_UNSUPPORTED", 0),
        ("ACCESS_OFF", ACCESS_OFF),
        ("ACCESS_ON", ACCESS_ON),
        ("ANSWER_FAILED", 0),
        ("ANSWER_DONE", ANSWER_DONE),
        ("ANSWER_REMOVED", ANSWER_REMOVED),
        ("ANSWER_UNAVAILABLE", ANSWER_UNAVAILABLE),
        ("ANSWER_OUT_OF_TIME", ANSWER_OUT_OF_TIME),
        ("PROGRESS_NONE", PROGRESS_NONE),
        ("PROGRESS_INDETERMINATE", PROGRESS_INDETERMINATE),
        ("PROGRESS_DETERMINATE", PROGRESS_DETERMINATE),
        ("PROGRESS_JOURNEY", PROGRESS_JOURNEY),
    ];
    assert_eq!(numbers, expected);
    let seconds = format!("waits at most {} seconds", MAX_SHIM_WAIT_MS / 1_000);
    assert!(HEADER.contains(&seconds), "the wait it names");
}

/// The functions `text` declares, by what comes before the name.
fn functions<'a>(text: &'a str, before: &[&str]) -> Vec<&'a str> {
    let lines = text.lines().map(str::trim_start);
    let mut names: Vec<&str> = lines
        .filter_map(|line| before.iter().find_map(|before| line.strip_prefix(before)))
        .filter(|rest| rest.starts_with("framebind_live_activity_"))
        .filter_map(|rest| rest.split_once('(').map(|(name, _)| name))
        .collect();
    names.sort_unstable();
    names
}

#[test]
fn the_header_declares_what_rust_calls() {
    let declared = functions(HEADER, &["void ", "int32_t "]);
    assert_eq!(declared.len(), 5);
    assert_eq!(functions(SHIM, &["fn "]), declared);
}
