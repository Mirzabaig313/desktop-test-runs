use super::{KeptLines, Lab};
use crate::pack::opaque::FrameOrdering;
use crate::renderer_config::IdentityCheck;
use crate::vulkan::lab::readback::{IdentityState, check_verdict, ordered_verdict};
use crate::vulkan::lab::replay::ReplayState;

/// A state with a failing verdict noted: 3 of 1,000 pixels differ, past the 0.15% bound.
fn failing_state() -> IdentityState {
    let a = vec![100_u8; 4_000];
    let mut b = a.clone();
    for pixel in b.as_chunks_mut::<4>().0.iter_mut().take(3) {
        pixel[1] += 1;
    }
    let mut state = IdentityState::new(IdentityCheck::Coordinates);
    let verdict = check_verdict(IdentityCheck::Coordinates, &a, &b, 1_000, 1_000);
    state.note(verdict.expect("same size"));
    state
}

/// A replay state whose window is full, so a line is due.
fn due_replay() -> ReplayState {
    let mut replay = ReplayState::new(32);
    for _ in 0..20 {
        replay.note(1_000, 3_494_608);
    }
    replay
}

#[test]
fn a_failing_verdict_outlives_a_lab_stop() {
    let mut state = failing_state();
    let mut replay = ReplayState::new(0);
    let mut kept = KeptLines::default();
    kept.keep_from(&mut replay, Some(&mut state));
    // The lab no longer holds it, and the backend's slot gives it once.
    assert_eq!(state.take_line(), None);
    let line = kept.take_identity_line(None).expect("the verdict is kept");
    assert_eq!(
        line,
        "identity stage=coordinates differing_pixels=3 max_channel_delta=1 pixels=1000 pass=0"
    );
    assert_eq!(kept.take_identity_line(None), None);
}

#[test]
fn both_opaque_verdicts_outlive_a_lab_stop() {
    let a = vec![100_u8; 4_000];
    let mut off = a.clone();
    off.as_chunks_mut::<4>().0[0][1] += 1;
    let mut state = IdentityState::new(IdentityCheck::Opaque);
    for (order, b) in [(FrameOrdering::Depth, &off), (FrameOrdering::Runs, &a)] {
        let verdict = ordered_verdict(IdentityCheck::Opaque, Some(order), &a, b, 1_000, 1_000);
        state.note(verdict.expect("same size"));
    }
    let mut kept = KeptLines::default();
    kept.keep_from(&mut ReplayState::new(0), Some(&mut state));
    assert_eq!(state.take_line(), None);
    let lines = kept.take_identity_line(None).expect("both are kept");
    let lines: Vec<&str> = lines.lines().collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("order=depth") && lines[0].ends_with("pass=0"));
    assert!(lines[1].contains("order=runs") && lines[1].ends_with("pass=1"));
    assert_eq!(kept.take_identity_line(None), None);
}

#[test]
fn a_kept_ordering_is_not_replaced_by_another() {
    let a = vec![100_u8; 4_000];
    let mut off = a.clone();
    off.as_chunks_mut::<4>().0[0][1] += 1;
    let note = |order, b: &[u8]| {
        let mut state = IdentityState::new(IdentityCheck::Opaque);
        let verdict = ordered_verdict(IdentityCheck::Opaque, Some(order), &a, b, 1_000, 1_000);
        state.note(verdict.expect("same size"));
        state
    };
    let mut kept = KeptLines::default();
    // An earlier lab kept a depth failure; a later one holds only a runs verdict. The depth line
    // stays.
    kept.keep_from(
        &mut ReplayState::new(0),
        Some(&mut note(FrameOrdering::Depth, &off)),
    );
    kept.keep_from(
        &mut ReplayState::new(0),
        Some(&mut note(FrameOrdering::Runs, &a)),
    );
    let lines = kept.take_identity_line(None).expect("kept");
    assert!(
        lines.contains("order=depth") && lines.contains("order=runs"),
        "{lines}"
    );
}

#[test]
fn a_due_replay_line_outlives_a_lab_stop() {
    let mut replay = due_replay();
    let mut kept = KeptLines::default();
    kept.keep_from(&mut replay, None);
    assert_eq!(replay.take_line(), None);
    let line = kept.take_replay_line(None).expect("the line is kept");
    assert!(line.starts_with("replay passes=32 frames=20 "), "{line}");
    assert_eq!(kept.take_replay_line(None), None);
}

#[test]
fn a_lab_with_nothing_due_keeps_nothing() {
    let mut state = IdentityState::new(IdentityCheck::SelfCheck);
    let mut replay = ReplayState::new(8);
    let mut kept = KeptLines::default();
    kept.keep_from(&mut replay, Some(&mut state));
    assert_eq!(kept.take_identity_line(None), None);
    assert_eq!(kept.take_replay_line(None), None);
}

/// A lab with null handles that has a failing verdict and a replay line due.
fn lab_with_lines_due() -> Lab {
    let mut lab = Lab::bare(32, Some(IdentityCheck::Coordinates));
    lab.state = due_replay();
    lab.identity = Some(failing_state());
    lab
}

#[test]
fn ending_a_lab_moves_its_due_lines() {
    let mut lab = lab_with_lines_due();
    let mut kept = KeptLines::default();
    lab.drain_due_lines(&mut kept);
    // The lab holds nothing of them any more.
    assert_eq!(lab.take_line(), None);
    assert_eq!(lab.take_identity_line(), None);
    // The backend's slot gives both, once, with no lab left.
    let verdict = kept.take_identity_line(None).expect("the verdict moved");
    assert!(verdict.ends_with("pass=0"), "{verdict}");
    let replay = kept.take_replay_line(None).expect("the line moved");
    assert!(replay.starts_with("replay passes=32 "), "{replay}");
    assert_eq!(kept.take_identity_line(None), None);
    assert_eq!(kept.take_replay_line(None), None);
}

#[test]
fn live_lines_come_before_kept_lines() {
    let mut kept = KeptLines::default();
    kept.keep_from(&mut due_replay(), Some(&mut failing_state()));
    let mut lab = lab_with_lines_due();
    // The live lab's lines first, then the kept ones, each once.
    let live = kept.take_replay_line(Some(&mut lab)).expect("live line");
    assert!(live.starts_with("replay passes=32 "), "{live}");
    assert!(
        kept.take_replay_line(Some(&mut lab)).is_some(),
        "the kept line follows"
    );
    assert_eq!(kept.take_replay_line(Some(&mut lab)), None);
    assert!(kept.take_identity_line(Some(&mut lab)).is_some());
    assert!(
        kept.take_identity_line(Some(&mut lab)).is_some(),
        "the kept verdict follows"
    );
    assert_eq!(kept.take_identity_line(Some(&mut lab)), None);
}
