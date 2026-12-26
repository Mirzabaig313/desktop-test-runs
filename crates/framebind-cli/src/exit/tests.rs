use super::{Failure, Outcome};

#[test]
fn each_outcome_has_its_exit_code() {
    assert_eq!(Outcome::Done.code(), 0);
    assert_eq!(Outcome::StepFailed.code(), 1);
    assert_eq!(Outcome::Setup.code(), 2);
    assert_eq!(Outcome::BadArguments.code(), 64);
}

#[test]
fn each_failure_carries_its_outcome_and_sentence() {
    for (failure, outcome) in [
        (Failure::step_failed("a step failed"), Outcome::StepFailed),
        (Failure::setup("a step failed"), Outcome::Setup),
        (
            Failure::bad_arguments("a step failed"),
            Outcome::BadArguments,
        ),
    ] {
        assert_eq!(failure.outcome(), outcome);
        assert_eq!(failure.to_string(), "a step failed");
    }
}

#[test]
fn a_closed_output_stops_with_done_silently() {
    let failure = Failure::output_closed();
    assert_eq!(failure.outcome(), Outcome::Done);
    assert_eq!(failure.message(), None);
    assert_eq!(failure.to_string(), "");
}
