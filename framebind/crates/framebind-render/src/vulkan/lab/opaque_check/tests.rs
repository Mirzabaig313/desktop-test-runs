use super::*;
use crate::backend::Warning;

#[test]
fn no_verdict_counts_once_for_the_lab() {
    let mut noted = false;
    let mut log = WarningLog::default();
    for _ in 0..3 {
        note_unavailable_once(&mut noted, &mut log, WARN_IDENTITY_UNAVAILABLE);
    }
    assert!(noted);
    assert_eq!(
        log.flush(),
        [Warning {
            kind: WARN_IDENTITY_UNAVAILABLE,
            count: 1
        }]
    );
}

#[test]
fn a_stranded_tail_is_taken_once_per_slot() {
    let mut state = OpaqueState::default();
    assert_eq!(state.take_stranded_tail(0), None);
    state.strand_tail(1, 4096..9000);
    // Another slot's fence says nothing about this tail: it stays.
    assert_eq!(state.take_stranded_tail(0), None);
    assert_eq!(state.take_stranded_tail(1), Some(4096..9000));
    // Taken: a later wait on the same slot has nothing to wipe.
    assert_eq!(state.take_stranded_tail(1), None);
}

#[test]
fn an_empty_stranded_tail_is_not_kept() {
    let mut state = OpaqueState::default();
    state.strand_tail(1, 4096..4096);
    assert_eq!(state.take_stranded_tail(1), None);
}
