//! `run linux` on a fake machine: the start, the exit codes and the check run's verdict.

use super::super::launch::{Verdict, ended};
use super::{Machine, TAR, good_program};
use crate::arguments::{Platform, Profile, RunOptions};
use crate::exit::Outcome;
use crate::system::fake::RunMode;
use crate::system::{Captured, MAX_CHECK_RUN_MS, Os, Status};

const PROGRAM: &str = "/work/hello/target/desktop/linux/debug/hello";
const PASS: &str = "fonts=1\npresented=1\nrest_frames=0 rest_cpu_ticks=0\n";

fn run_options(check: bool) -> RunOptions {
    RunOptions {
        platform: Platform::Linux,
        check,
        ..RunOptions::default()
    }
}

/// A machine whose app ends with `answer`.
fn machine(check: bool, answer: Captured) -> Machine {
    let mut machine = Machine::new();
    let arguments: &[&str] = if check { &["--check"] } else { &[] };
    machine.fake.answer(PROGRAM, arguments, answer);
    machine
}

/// The sentence of a check run that ended with `code` after `log`.
fn check_failure(code: i32, log: &str) -> String {
    let machine = machine(true, Captured::exited(code, "", log));
    let failure = machine.runs(&run_options(true)).0.expect_err("failed");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    failure.to_string()
}

#[test]
fn run_starts_the_copied_binary() {
    let machine = machine(false, Captured::exited(0, "", ""));
    let (outcome, console) = machine.runs(&run_options(false));
    assert_eq!(outcome, Ok(()));
    let (mode, app) = machine.fake.recorded().pop().expect("a run");
    assert_eq!(mode, RunMode::Supervised);
    assert_eq!(app.command_line(), PROGRAM);
    assert_eq!(app.folder().to_string_lossy(), "/work/hello");
    assert!(!app.reads_input());
    assert!(
        console.out().ends_with("Ctrl-C ends it.\n"),
        "{}",
        console.out()
    );
}

#[test]
fn the_environment_reaches_the_app_unchanged() {
    let mut machine = machine(false, Captured::exited(0, "", ""));
    machine
        .fake
        .variable("FRAMEBIND_RENDERER", "SECRET-LAB-VALUE");
    let (outcome, console) = machine.runs(&run_options(false));
    assert_eq!(outcome, Ok(()));
    let app = machine.fake.invocations().pop().expect("a run");
    assert!(app.variables_set().is_empty() && app.variables_removed().is_empty());
    let printed = console.out() + &console.err();
    assert!(!printed.contains("SECRET") && !printed.contains("RENDERER"));
}

#[test]
fn a_release_run_packs_no_archive() {
    let mut machine = Machine::new();
    let program = PROGRAM.replace("debug", "release");
    machine
        .fake
        .answer(&program, &[], Captured::exited(0, "", ""));
    let options = RunOptions {
        profile: Profile::Release,
        ..run_options(false)
    };
    assert_eq!(machine.runs(&options).0, Ok(()));
    assert!(!machine.ran().iter().any(|line| line.starts_with(TAR)));
}

#[test]
fn a_run_goes_on_where_no_entry_can_be() {
    let mut machine = Machine::at(Os::Linux, "/work/100%");
    let program = "/work/100%/target/desktop/linux/debug/hello";
    machine
        .fake
        .answer(program, &[], Captured::exited(0, "", ""));
    let (outcome, console) = machine.runs(&run_options(false));
    assert_eq!(outcome, Ok(()));
    assert!(console.out().contains("share/ is not written"));
    assert_eq!(machine.files_in("target/desktop/linux/debug"), ["hello"]);
}

#[test]
fn a_run_off_linux_is_refused() {
    for os in [Os::MacOs, Os::Windows] {
        let machine = Machine::at(os, "/work/hello");
        let failure = machine.runs(&run_options(false)).0.expect_err("refused");
        assert_eq!(failure.outcome(), Outcome::Setup);
        assert!(machine.ran().is_empty());
    }
}

#[test]
fn each_exit_code_has_its_sentence() {
    for (code, sentence) in [
        (Some(2), "the app refused to start; its line above says why"),
        (
            Some(3),
            "no Vulkan device draws here; framebind doctor checks the driver",
        ),
        (
            Some(4),
            "no Wayland display; X11 sessions do not run 0.1.0 apps",
        ),
        (Some(101), "the app panicked"),
        (Some(7), "the app ended with exit code 7"),
        (None, "the app was ended by a signal"),
    ] {
        let failure = ended(Platform::Linux, Status { code }).expect_err("failed");
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        assert_eq!(failure.to_string(), sentence);
    }
    assert_eq!(ended(Platform::Linux, Status { code: Some(0) }), Ok(()));
    let machine = machine(false, Captured::exited(3, "", ""));
    assert!(machine.runs(&run_options(false)).0.is_err());
}

#[test]
fn check_passes_on_presented_then_rest() {
    let machine = machine(true, Captured::exited(0, "", PASS));
    let (outcome, console) = machine.runs(&run_options(true));
    assert_eq!(outcome, Ok(()));
    assert_eq!(console.err(), PASS, "the app's lines go on unchanged");
    assert!(console.out().ends_with("ok check\n"));
    let (mode, app) = machine.fake.recorded().pop().expect("a run");
    assert_eq!(mode, RunMode::LinesWithin(Some(MAX_CHECK_RUN_MS)));
    assert_eq!(app.command_line(), format!("{PROGRAM} --check"));
}

#[test]
fn check_fails_on_a_frame_at_rest() {
    for (log, reason) in [
        (
            "presented=1\nrest_frames=2 rest_cpu_ticks=0\n",
            "the app drew at rest",
        ),
        (
            "presented=1\nrest_frames=0 rest_cpu_ticks=1\n",
            "the app used the processor at rest, for one tick of the system's clock; on a busy \
             machine that can be chance, so run the check once more",
        ),
        (
            "presented=1\nrest_frames=0 rest_cpu_ticks=2\n",
            "the app used the processor at rest",
        ),
        (
            "presented=0\nrest_frames=0 rest_cpu_ticks=0\n",
            "no frame was presented",
        ),
        ("rest_frames=0 rest_cpu_ticks=0\n", "no frame was presented"),
    ] {
        assert_eq!(check_failure(0, log), format!("the check failed: {reason}"));
    }
}

#[test]
fn a_malformed_check_line_fails() {
    for log in [
        "presented=",
        "presented=1 ",
        "presented=x",
        "presented=+1",
        "presented=1234567890123456789",
    ] {
        let wanted = "the check failed: a presented line is malformed";
        assert_eq!(check_failure(0, &format!("{log}\n{PASS}")), wanted, "{log}");
    }
    for rest in [
        "rest_frames=0",
        "rest_frames=0 rest_cpu_ticks=",
        "rest_frames= rest_cpu_ticks=0",
        "rest_frames=0  rest_cpu_ticks=0",
        "rest_cpu_ticks=0 rest_frames=0",
        "rest_frames=0 rest_cpu_ticks=0 more",
    ] {
        let mut verdict = Verdict::default();
        verdict.read("presented=1");
        verdict.read(rest);
        assert_eq!(
            verdict.outcome,
            Some(Err("the line about rest is malformed")),
            "{rest}"
        );
    }
}

#[test]
fn check_fails_past_its_deadline() {
    let mut machine = machine(true, Captured::exited(0, "", PASS));
    machine.fake.endless(PROGRAM, &["--check"]);
    let failure = machine.runs(&run_options(true)).0.expect_err("failed");
    assert_eq!(
        failure.to_string(),
        "the check failed: the app did not end within 20 s"
    );
}

#[test]
fn check_needs_a_clean_exit_and_a_verdict() {
    assert_eq!(check_failure(101, PASS), "the app panicked");
    assert_eq!(
        check_failure(4, "start_error=NoDisplay\n"),
        "no Wayland display; X11 sessions do not run 0.1.0 apps"
    );
    assert_eq!(
        check_failure(0, "presented=1\n"),
        "the check failed: the app ended before it came to rest"
    );
}

#[test]
fn a_failed_build_starts_nothing() {
    let mut machine = machine(false, Captured::exited(0, "", ""));
    let mut program = good_program();
    program[0] = 0;
    machine.makes(&program);
    assert!(machine.runs(&run_options(false)).0.is_err());
    assert!(!machine.ran().contains(&PROGRAM.to_owned()));
}
