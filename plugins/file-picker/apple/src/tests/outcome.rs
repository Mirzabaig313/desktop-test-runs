//! The one end of a pick: the first counts, whatever comes after it, and a lost one still ends
//! the wait.

use std::sync::mpsc;

use framebind_plugin_file_picker::platform::ErrorCode;

use super::fake::{DropTell, FakeFile};
use crate::outcome::{Outcome, PickAnswer, PickRefusal, new_pick};

/// One way a pick ends, by its name.
type End = (&'static str, fn(&PickAnswer, &PickRefusal, FakeFile));

/// Every end a picker or a cancel can give.
const ENDS: [End; 4] = [
    ("picked", |answer, _, file| answer.picked(Box::new(file))),
    ("closed", |answer, _, _| answer.closed()),
    ("failed", |answer, _, _| answer.failed()),
    ("cancelled", |_, refusal, _| refusal.end()),
];

fn name_of(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Picked(_) => "picked",
        Outcome::Closed => "closed",
        Outcome::Failed(ErrorCode::Cancelled) => "cancelled",
        Outcome::Failed(_) => "failed",
    }
}

#[test]
fn the_first_end_counts_in_any_order() {
    for first in ENDS {
        for second in ENDS {
            let (wait, answer, refusal) = new_pick();
            let (dropped_to, dropped) = mpsc::channel();
            for (_, end) in [first, second] {
                let file = FakeFile {
                    dropped: Some(DropTell(dropped_to.clone())),
                    ..FakeFile::named("a")
                };
                end(&answer, &refusal, file);
            }
            drop(answer);
            let outcome = wait.wait();
            let case = (first.0, second.0);
            assert_eq!(name_of(&outcome), first.0, "{case:?}");
            // The first pick's file is kept for the read; every other one is let go.
            let kept = usize::from(first.0 == "picked");
            assert_eq!(dropped.try_iter().count(), 2 - kept, "{case:?}");
        }
    }
}

#[test]
fn a_lost_answer_ends_the_wait() {
    let (wait, answer, _refusal) = new_pick();
    drop(answer);
    assert_eq!(name_of(&wait.wait()), "failed");
}

#[test]
fn a_refused_or_ended_pick_is_not_wanted() {
    let (_wait, answer, refusal) = new_pick();
    assert!(answer.is_wanted());
    refusal.refuse();
    assert!(!answer.is_wanted());
    let (_wait, answer, _refusal) = new_pick();
    answer.closed();
    assert!(!answer.is_wanted());
}
