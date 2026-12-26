//! `run` through the fake system: the device choice, the build for its ABI, install, launch,
//! the process id and the log, with every exit code and the parsers' refusals. No test touches
//! a device; every adb answer is a fixture.

use std::cell::RefCell;
use std::time::Duration;

use super::{
    PID_ATTEMPTS, PID_PAUSE, PidAnswer, launch, launcher_component, read_pidof, read_process_list,
    start_failed,
};
use crate::apk::tests::{Machine, described};
use crate::arguments::{Profile, RunOptions};
use crate::exit::{Failure, Outcome};
use crate::system::fake::{RunMode, in_unix_form};
use crate::system::{Captured, Os};

const ID: &str = "com.example.hello";
const COMPONENT: &str = "com.example.hello/com.example.hello.MainActivity";
const SERIAL: &str = "R5CT";
const NOTICE: &str = "Confirm the install on the phone if it asks.\n";
const LISTED: &str = "List of devices attached\nR5CT\tdevice\n";
const RESOLVE: [&str; 7] = [
    "shell",
    "cmd",
    "package",
    "resolve-activity",
    "--brief",
    "-c",
    "android.intent.category.LAUNCHER",
];

/// What a run said, each text with the number of tool runs made before it was said.
type Said = Vec<(String, usize)>;

fn exited(code: i32, output: &str) -> Captured {
    Captured::exited(code, output, "")
}

/// Answers `adb` with `arguments` on device `serial` (`-s <serial>` first).
fn on_device(machine: &mut Machine, serial: &str, rest: &[&str], answer: Captured) {
    let mut arguments = vec!["-s", serial];
    arguments.extend_from_slice(rest);
    let adb = machine.text(&machine.adb());
    machine.fake.replace_answer(&adb, &arguments, answer);
}

fn devices(machine: &mut Machine, listing: &str) {
    machine.answer_adb(&["devices"], listing);
}

/// Everything a good run on device `serial` of `abi` asks, with process id 4242.
fn answer_device(machine: &mut Machine, serial: &str, abi: &str, profile: &str) {
    let line = format!("-Pframebind.abis={abi}");
    let task = if profile == "release" {
        "assembleRelease"
    } else {
        "assembleDebug"
    };
    machine.answer_gradle(&[&line, task], 0);
    on_device(
        machine,
        serial,
        &["shell", "getprop", "ro.product.cpu.abi"],
        exited(0, &format!("{abi}\r\n")),
    );
    let apk = machine.text(&machine.apk(profile));
    on_device(machine, serial, &["install", "-r", &apk], exited(0, ""));
    let mut resolve = RESOLVE.to_vec();
    resolve.push(ID);
    on_device(
        machine,
        serial,
        &resolve,
        exited(
            0,
            &format!(
                "priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=true\r\n\
                 {COMPONENT}\r\n"
            ),
        ),
    );
    on_device(
        machine,
        serial,
        &["shell", "am", "start", "-n", COMPONENT],
        exited(
            0,
            "Starting: Intent { cmp=com.example.hello/.MainActivity }\r\n",
        ),
    );
    on_device(
        machine,
        serial,
        &["shell", "pidof", ID],
        exited(0, "4242\r\n"),
    );
    on_device(
        machine,
        serial,
        &["logcat", "--pid=4242", "-s", "Framebind"],
        exited(0, ""),
    );
}

/// One attached device, `SERIAL` on `abi`, and a good run.
fn one_device(os: Os, abi: &str) -> Machine {
    let mut machine = Machine::new(os);
    devices(&mut machine, LISTED);
    answer_device(&mut machine, SERIAL, abi, "debug");
    machine
}

fn options(device: Option<&str>) -> RunOptions {
    RunOptions {
        profile: Profile::Debug,
        device: device.map(str::to_owned),
        ..RunOptions::default()
    }
}

fn go(machine: &Machine, options: &RunOptions) -> (Result<(), Failure>, Said) {
    let said = RefCell::new(Said::new());
    let result = launch(options, false, &machine.fake, &mut |text| {
        said.borrow_mut()
            .push((text.to_owned(), machine.fake.invocations().len()));
        Ok(())
    });
    (result, said.into_inner())
}

fn assert_failure(result: Result<(), Failure>, outcome: Outcome, message: &str) {
    let failure = result.expect_err("refused");
    assert_eq!(failure.outcome(), outcome, "{failure}");
    assert_eq!(failure.message(), Some(message));
}

/// The arguments of every adb run, after the program name.
fn adb_runs(machine: &Machine) -> Vec<Vec<String>> {
    machine
        .runs()
        .into_iter()
        .filter(|(name, _)| name.starts_with("adb"))
        .map(|(_, arguments)| arguments)
        .collect()
}

fn serials_used(machine: &Machine) -> Vec<String> {
    adb_runs(machine)
        .into_iter()
        .filter(|arguments| arguments.first().map(String::as_str) == Some("-s"))
        .map(|arguments| arguments[1].clone())
        .collect()
}

#[test]
fn the_flag_wins_over_android_serial() {
    let mut machine = Machine::new(Os::Linux);
    devices(
        &mut machine,
        "List of devices attached\nA1\tdevice\nB2\tdevice\n",
    );
    answer_device(&mut machine, "A1", "arm64-v8a", "debug");
    machine.fake.variable("ANDROID_SERIAL", "B2");
    let (result, _) = go(&machine, &options(Some("A1")));
    assert_eq!(result, Ok(()));
    let used = serials_used(&machine);
    assert!(!used.is_empty());
    assert!(used.iter().all(|serial| serial == "A1"), "{used:?}");
}

#[test]
fn android_serial_picks_among_several() {
    let mut machine = Machine::new(Os::Linux);
    devices(
        &mut machine,
        "List of devices attached\nA1\tdevice\nB2\tdevice\n",
    );
    answer_device(&mut machine, "B2", "arm64-v8a", "debug");
    machine.fake.variable("ANDROID_SERIAL", "B2");
    assert_eq!(go(&machine, &options(None)).0, Ok(()));
    assert!(serials_used(&machine).iter().all(|serial| serial == "B2"));
}

#[test]
fn android_serial_wins_over_the_one_device() {
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    machine.fake.variable("ANDROID_SERIAL", "B2");
    assert_failure(
        go(&machine, &options(None)).0,
        Outcome::Setup,
        "the device named by --device or ANDROID_SERIAL is not attached; adb devices lists \
         the attached ones",
    );
    assert_eq!(
        adb_runs(&machine),
        [["devices"]],
        "the one device is not used"
    );
}

#[test]
fn an_empty_android_serial_is_no_choice() {
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    machine.fake.variable("ANDROID_SERIAL", "");
    assert_eq!(go(&machine, &options(None)).0, Ok(()));
    assert!(serials_used(&machine).iter().all(|serial| serial == SERIAL));
}

#[test]
fn several_devices_without_a_choice_is_setup() {
    let mut machine = Machine::new(Os::Linux);
    devices(
        &mut machine,
        "List of devices attached\nA1\tdevice\nB2\tdevice\n",
    );
    assert_failure(
        go(&machine, &options(None)).0,
        Outcome::Setup,
        "adb lists more than one device; choose one with --device <serial> or ANDROID_SERIAL",
    );
    assert_eq!(machine.runs().len(), 1, "nothing runs after adb devices");
}

#[test]
fn no_device_or_an_unauthorized_one_is_setup() {
    let mut machine = Machine::new(Os::Linux);
    devices(&mut machine, "List of devices attached\nold\toffline\n");
    assert_failure(
        go(&machine, &options(None)).0,
        Outcome::Setup,
        "adb lists no ready device; connect a phone with USB debugging on, or start an \
         emulator",
    );
    devices(&mut machine, "List of devices attached\nx\tunauthorized\n");
    let allow = "the attached device is not authorized: allow USB debugging on the device";
    assert_failure(go(&machine, &options(None)).0, Outcome::Setup, allow);
    assert_failure(go(&machine, &options(Some("x"))).0, Outcome::Setup, allow);
    devices(&mut machine, "List of devices attached\nold\toffline\n");
    assert_failure(
        go(&machine, &options(Some("old"))).0,
        Outcome::Setup,
        "the device named by --device or ANDROID_SERIAL is not ready; adb devices shows its \
         state",
    );
}

#[test]
fn an_odd_serial_is_refused_before_adb_runs() {
    let machine = one_device(Os::Linux, "arm64-v8a");
    for odd in ["a b", "-s", "x;reboot", "a$b", ""] {
        let (result, said) = go(&machine, &options(Some(odd)));
        assert_failure(
            result,
            Outcome::BadArguments,
            "--device takes a serial of letters, digits, '.', '_', ':' and '-'",
        );
        assert!(said.is_empty());
    }
    assert!(machine.runs().is_empty(), "no tool ran");
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    machine.fake.variable("ANDROID_SERIAL", "a b");
    assert_failure(
        go(&machine, &options(None)).0,
        Outcome::Setup,
        "ANDROID_SERIAL is not a serial the tool passes to adb",
    );
    assert!(machine.runs().is_empty(), "no tool ran");
}

#[test]
fn a_listed_serial_the_tool_cannot_pass_on_is_setup() {
    let mut machine = Machine::new(Os::Linux);
    devices(
        &mut machine,
        "List of devices attached\nbad;serial\tdevice\n",
    );
    assert_failure(
        go(&machine, &options(None)).0,
        Outcome::Setup,
        "adb lists a device whose serial the tool does not pass on to adb",
    );
    assert_eq!(machine.runs().len(), 1);
}

#[test]
fn the_build_uses_the_devices_abi() {
    for abi in ["arm64-v8a", "x86_64"] {
        let machine = one_device(Os::Linux, abi);
        assert_eq!(go(&machine, &options(None)).0, Ok(()), "{abi}");
        let gradle = machine
            .runs()
            .into_iter()
            .find(|(name, _)| name == "gradlew")
            .expect("Gradle ran");
        assert_eq!(
            gradle.1,
            [
                format!("-Pframebind.abis={abi}"),
                "assembleDebug".to_owned()
            ]
        );
    }
}

#[test]
fn the_named_devices_abi_is_the_one_built() {
    let mut machine = Machine::new(Os::Linux);
    devices(
        &mut machine,
        "List of devices attached\nA1\tdevice\nB2\tdevice\n",
    );
    answer_device(&mut machine, "B2", "x86_64", "debug");
    assert_eq!(go(&machine, &options(Some("B2"))).0, Ok(()));
    let asked = adb_runs(&machine)
        .into_iter()
        .find(|arguments| arguments.contains(&"getprop".to_owned()))
        .expect("getprop ran");
    assert_eq!(asked[..2], ["-s", "B2"]);
}

#[test]
fn release_builds_and_installs_the_release_apk() {
    let mut machine = Machine::new(Os::Linux);
    devices(&mut machine, LISTED);
    answer_device(&mut machine, SERIAL, "arm64-v8a", "release");
    let release = RunOptions {
        profile: Profile::Release,
        ..RunOptions::default()
    };
    assert_eq!(go(&machine, &release).0, Ok(()));
    let install = adb_runs(&machine)
        .into_iter()
        .find(|arguments| arguments.contains(&"install".to_owned()))
        .expect("install ran");
    assert_eq!(
        install[4],
        in_unix_form(&machine.text(&machine.apk("release")))
    );
}

#[test]
fn an_unknown_device_abi_is_setup() {
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    on_device(
        &mut machine,
        SERIAL,
        &["shell", "getprop", "ro.product.cpu.abi"],
        exited(0, "armeabi-v7a\n"),
    );
    assert_failure(
        go(&machine, &options(None)).0,
        Outcome::Setup,
        "the device's ABI is not arm64-v8a or x86_64, the two a build makes",
    );
    assert!(machine.runs().iter().all(|(name, _)| name != "gradlew"));
}

#[test]
fn the_install_line_is_printed_first() {
    let machine = one_device(Os::Linux, "arm64-v8a");
    let (result, said) = go(&machine, &options(None));
    assert_eq!(result, Ok(()));
    assert_eq!(said[0].0, NOTICE);
    let (_, install) = &machine.runs()[said[0].1];
    assert_eq!(install[2], "install", "the next run after the line");
    assert!(
        machine.runs()[..said[0].1]
            .iter()
            .all(|(_, arguments)| arguments.get(2).map(String::as_str) != Some("install")),
        "no install before the line"
    );
}

#[test]
fn a_failed_install_is_a_step_failure() {
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    let apk = machine.text(&machine.apk("debug"));
    on_device(
        &mut machine,
        SERIAL,
        &["install", "-r", &apk],
        exited(1, ""),
    );
    let (result, said) = go(&machine, &options(None));
    assert_failure(
        result,
        Outcome::StepFailed,
        "adb install failed; its message is above",
    );
    assert_eq!(said.len(), 1, "only the install line was said");
    let last = adb_runs(&machine).pop().expect("adb ran");
    assert_eq!(last[2], "install", "nothing runs after the install");
}

#[test]
fn a_build_failure_stops_before_the_install() {
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    machine.answer_gradle(&["-Pframebind.abis=arm64-v8a", "assembleDebug"], 1);
    let (result, said) = go(&machine, &options(None));
    assert_eq!(result.expect_err("failed").outcome(), Outcome::StepFailed);
    assert!(said.is_empty(), "the install line waits for the build");
    assert!(
        adb_runs(&machine)
            .iter()
            .all(|arguments| !arguments.contains(&"install".to_owned()))
    );
}

#[test]
fn an_unexpected_resolve_answer_fails() {
    let bad = [
        "",
        "No activity found\n",
        "priority=0\n",
        "com.example.hello/\n",
        "com.example.hello/.Main extra\n",
        "com.example.hello/.Main;reboot\n",
        "com.example.hello/.Main$Inner\n",
        "com.example.hello/.Ma in\n",
        "com.example.hello/..Main\n",
        "com.example.hello/.9Main\n",
        "com.example.other/.Main\n",
        "other/com.example.hello.Main\n",
        "/.Main\n",
        "com.example.hello/.Main\ncom.example.hello/.Other\n",
        "com.example.hello/.Main\ncom.example.hello/.Main\n",
        "com.example.hello/.Main\nwarning: a/b\n",
        "warning: a/b\ncom.example.hello/.Main\n",
    ];
    for answer in bad {
        let mut machine = one_device(Os::Linux, "arm64-v8a");
        let mut resolve = RESOLVE.to_vec();
        resolve.push(ID);
        on_device(&mut machine, SERIAL, &resolve, exited(0, answer));
        assert_failure(
            go(&machine, &options(None)).0,
            Outcome::StepFailed,
            "adb gave no single launcher activity in the form package/class",
        );
        assert!(
            adb_runs(&machine)
                .iter()
                .all(|arguments| !arguments.contains(&"am".to_owned())),
            "{answer:?}: the app was not started"
        );
    }
}

#[test]
fn a_failed_resolve_is_a_step_failure() {
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    let mut resolve = RESOLVE.to_vec();
    resolve.push(ID);
    let good = format!("{COMPONENT}\n");
    on_device(&mut machine, SERIAL, &resolve, exited(1, &good));
    assert_failure(
        go(&machine, &options(None)).0,
        Outcome::StepFailed,
        "adb gave no single launcher activity in the form package/class",
    );
}

#[test]
fn launcher_lines_are_read_exactly() {
    let lines = |text: &str| Captured::exited(0, text, "").output_lines();
    let id = "com.example.hello";
    for (answer, component) in [
        (
            "priority=0 isDefault=true\r\ncom.example.hello/.MainActivity\r\n",
            "com.example.hello/.MainActivity",
        ),
        (
            "com.example.hello/com.example.hello.ui.Main_1\n\n",
            "com.example.hello/com.example.hello.ui.Main_1",
        ),
        ("  com.example.hello/.A  \n", "com.example.hello/.A"),
    ] {
        assert_eq!(
            launcher_component(&lines(answer), id).as_deref(),
            Some(component),
            "{answer:?}"
        );
    }
    let long = format!("com.example.hello/.{}", "a".repeat(300));
    assert_eq!(launcher_component(&lines(&long), id), None);
}

#[test]
fn a_failed_start_is_a_step_failure() {
    for answer in [
        exited(1, "Starting: Intent { cmp=x }\n"),
        exited(
            0,
            "Starting: Intent { cmp=x }\nError type 3\nError: Activity class does not exist.\n",
        ),
        exited(0, "Error: Activity class {a/b} does not exist.\n"),
    ] {
        let mut machine = one_device(Os::Linux, "arm64-v8a");
        on_device(
            &mut machine,
            SERIAL,
            &["shell", "am", "start", "-n", COMPONENT],
            answer,
        );
        assert_failure(
            go(&machine, &options(None)).0,
            Outcome::StepFailed,
            "the device did not start the app",
        );
        assert!(
            adb_runs(&machine)
                .iter()
                .all(|arguments| !arguments.contains(&"pidof".to_owned()))
        );
    }
    assert!(!start_failed(&exited(
        0,
        "Starting: Intent { cmp=x }\nWarning: a\n"
    )));
}

#[test]
fn logcat_follows_the_apps_pid() {
    let machine = one_device(Os::Linux, "arm64-v8a");
    assert_eq!(go(&machine, &options(None)).0, Ok(()));
    let recorded = machine.fake.recorded();
    let (mode, last) = recorded.last().expect("runs");
    assert_eq!(*mode, RunMode::Streamed, "the log reaches the terminal");
    assert_eq!(
        described(last).1,
        ["-s", SERIAL, "logcat", "--pid=4242", "-s", "Framebind"]
    );
    assert_eq!(last.folder(), machine.app.as_path());
}

#[test]
fn logcat_ending_with_an_error_fails() {
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    let arguments = ["logcat", "--pid=4242", "-s", "Framebind"];
    on_device(&mut machine, SERIAL, &arguments, exited(1, ""));
    assert_failure(
        go(&machine, &options(None)).0,
        Outcome::StepFailed,
        "adb logcat ended with an error",
    );
    on_device(
        &mut machine,
        SERIAL,
        &arguments,
        Captured {
            status: crate::system::Status { code: None },
            output: Vec::new(),
            error: Vec::new(),
        },
    );
    assert_failure(
        go(&machine, &options(None)).0,
        Outcome::StepFailed,
        "adb logcat ended with an error",
    );
}

#[test]
fn an_unreadable_process_id_is_refused_at_once() {
    for answer in ["abc\n", "-5\n", "0\n", "42x\n", "\n", "4242 x\n"] {
        let mut machine = one_device(Os::Linux, "arm64-v8a");
        on_device(
            &mut machine,
            SERIAL,
            &["shell", "pidof", ID],
            exited(0, answer),
        );
        assert_failure(
            go(&machine, &options(None)).0,
            Outcome::StepFailed,
            "the device's process list is not in a form the tool reads",
        );
        assert_eq!(pidof_runs(&machine), 1, "{answer:?}: no retry");
        assert!(
            adb_runs(&machine)
                .iter()
                .all(|arguments| !arguments.contains(&"logcat".to_owned())),
            "{answer:?}"
        );
    }
}

fn pidof_runs(machine: &Machine) -> usize {
    adb_runs(machine)
        .iter()
        .filter(|arguments| arguments.contains(&"pidof".to_owned()))
        .count()
}

#[test]
fn several_process_ids_are_retried_to_the_bound() {
    for answer in ["4242 4243\n", "4242\n4243\n"] {
        let mut machine = one_device(Os::Linux, "arm64-v8a");
        on_device(
            &mut machine,
            SERIAL,
            &["shell", "pidof", ID],
            exited(0, answer),
        );
        assert_failure(
            go(&machine, &options(None)).0,
            Outcome::StepFailed,
            "more than one process of the app runs (another user, or one still stopping); \
             stop the others and run it again",
        );
        assert_eq!(pidof_runs(&machine), PID_ATTEMPTS, "{answer:?}");
        assert!(
            adb_runs(&machine)
                .iter()
                .all(|arguments| !arguments.contains(&"logcat".to_owned())),
            "{answer:?}"
        );
    }
}

#[test]
fn a_second_process_that_stops_is_waited_for() {
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    let adb = machine.text(&machine.adb());
    let pidof = ["-s", SERIAL, "shell", "pidof", ID];
    machine
        .fake
        .replace_answer(&adb, &pidof, exited(0, "4100 4242\n"));
    machine.fake.answer(&adb, &pidof, exited(0, "4242\n"));
    assert_eq!(go(&machine, &options(None)).0, Ok(()));
    assert_eq!(pidof_runs(&machine), 2);
    assert_eq!(machine.fake.pauses(), [PID_PAUSE]);
}

#[test]
fn pidof_answers_are_classified() {
    let error = |code: i32, text: &str| Captured::exited(code, "", text);
    assert_eq!(read_pidof(&exited(0, "4242\r\n")), PidAnswer::Found(4242));
    assert_eq!(read_pidof(&exited(1, "")), PidAnswer::NotRunning);
    assert_eq!(read_pidof(&exited(1, "\r\n")), PidAnswer::NotRunning);
    for unavailable in [
        exited(127, ""),
        error(127, "/system/bin/sh: pidof: not found\n"),
        error(1, "error: device offline\n"),
        Captured {
            status: crate::system::Status { code: None },
            output: Vec::new(),
            error: Vec::new(),
        },
    ] {
        assert_eq!(read_pidof(&unavailable), PidAnswer::Unavailable);
    }
    assert_eq!(read_pidof(&exited(0, "1 2")), PidAnswer::Several);
    assert_eq!(read_pidof(&exited(0, "1\n2\n")), PidAnswer::Several);
    for unreadable in ["1 x", "x", "4294967296", "+5", "00", "5\u{660}", "1 0"] {
        assert_eq!(
            read_pidof(&exited(0, unreadable)),
            PidAnswer::Unreadable,
            "{unreadable}"
        );
    }
}

#[test]
fn a_missing_pidof_falls_back_to_ps() {
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    on_device(
        &mut machine,
        SERIAL,
        &["shell", "pidof", ID],
        exited(127, ""),
    );
    on_device(
        &mut machine,
        SERIAL,
        &["shell", "ps", "-A", "-o", "PID,NAME"],
        exited(
            0,
            "  PID NAME\r\n    1 init\r\n 4242 com.example.hello\r\n 4300 com.example.hello:svc\r\n",
        ),
    );
    assert_eq!(go(&machine, &options(None)).0, Ok(()));
    let last = adb_runs(&machine).pop().expect("adb ran");
    assert_eq!(last[3], "--pid=4242");
}

#[test]
fn process_lists_are_read_strictly() {
    let list = |text: &str| read_process_list(&exited(0, text), ID);
    assert_eq!(
        list("PID NAME\n 7 a\n 9 com.example.hello\n"),
        PidAnswer::Found(9)
    );
    assert_eq!(list("PID NAME\n 7 a\n"), PidAnswer::NotRunning);
    assert_eq!(list("PID NAME\n"), PidAnswer::NotRunning);
    assert_eq!(
        list("PID NAME\n 9 com.example.hello\n 8 com.example.hello\n"),
        PidAnswer::Several
    );
    for unreadable in [
        "",
        "USER PID NAME\n",
        "PID NAME\n x com.example.hello\n",
        "PID NAME\n 9\n",
        "garbage\n 9 com.example.hello\n",
        "PID NAME\n 4294967296 com.example.hello\n",
    ] {
        assert_eq!(list(unreadable), PidAnswer::Unreadable, "{unreadable:?}");
    }
    assert_eq!(
        read_process_list(&exited(1, "PID NAME\n 9 com.example.hello\n"), ID),
        PidAnswer::Unreadable
    );
}

#[test]
fn a_process_that_never_appears_fails_at_the_bound() {
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    on_device(&mut machine, SERIAL, &["shell", "pidof", ID], exited(1, ""));
    assert_failure(
        go(&machine, &options(None)).0,
        Outcome::StepFailed,
        "the app's process did not appear within 5 seconds of the start; if the app stopped \
         at launch, adb logcat -b crash shows why",
    );
    assert_eq!(pidof_runs(&machine), PID_ATTEMPTS);
    assert_eq!(PID_ATTEMPTS, 20);
    assert_eq!(PID_PAUSE, Duration::from_millis(250));
    assert_eq!(
        machine.fake.pauses(),
        vec![PID_PAUSE; PID_ATTEMPTS - 1],
        "a pause between tries, none before the first"
    );
}

#[test]
fn a_process_found_on_a_later_try_is_followed() {
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    let adb = machine.text(&machine.adb());
    let pidof = ["-s", SERIAL, "shell", "pidof", ID];
    machine.fake.replace_answer(&adb, &pidof, exited(1, ""));
    machine.fake.answer(&adb, &pidof, exited(1, ""));
    machine.fake.answer(&adb, &pidof, exited(0, "4242\n"));
    assert_eq!(go(&machine, &options(None)).0, Ok(()));
    assert_eq!(pidof_runs(&machine), 3);
    assert_eq!(machine.fake.pauses(), [PID_PAUSE; 2], "none after the find");
}

#[test]
fn a_process_found_at_once_waits_for_nothing() {
    let machine = one_device(Os::Linux, "arm64-v8a");
    assert_eq!(go(&machine, &options(None)).0, Ok(()));
    assert!(machine.fake.pauses().is_empty());
}

#[test]
fn nothing_changes_the_device() {
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    on_device(
        &mut machine,
        SERIAL,
        &["shell", "pidof", ID],
        exited(127, ""),
    );
    on_device(
        &mut machine,
        SERIAL,
        &["shell", "ps", "-A", "-o", "PID,NAME"],
        exited(0, "PID NAME\n 4242 com.example.hello\n"),
    );
    assert_eq!(go(&machine, &options(None)).0, Ok(()));
    let allowed: [&[&str]; 7] = [
        &["devices"],
        &["shell", "getprop"],
        &["install", "-r"],
        &["shell", "cmd", "package", "resolve-activity"],
        &["shell", "am", "start", "-n"],
        &["shell", "pidof"],
        &["shell", "ps", "-A", "-o", "PID,NAME"],
    ];
    for arguments in adb_runs(&machine) {
        let rest: Vec<&str> = if arguments[0] == "-s" {
            arguments[2..].iter().map(String::as_str).collect()
        } else {
            arguments.iter().map(String::as_str).collect()
        };
        let known = allowed.iter().any(|prefix| rest.starts_with(prefix))
            || rest.first() == Some(&"logcat") && !rest.contains(&"-c");
        assert!(known, "{arguments:?}");
    }
}

#[test]
fn windows_uses_adb_exe() {
    let machine = one_device(Os::Windows, "x86_64");
    assert_eq!(go(&machine, &options(None)).0, Ok(()));
    let adb_programs: Vec<String> = machine
        .fake
        .invocations()
        .iter()
        .map(|invocation| invocation.program().to_string_lossy().into_owned())
        .filter(|program| program.contains("platform-tools"))
        .collect();
    assert!(adb_programs.len() > 5);
    assert!(
        adb_programs
            .iter()
            .all(|program| program.ends_with("adb.exe")),
        "{adb_programs:?}"
    );
    let wrapper = machine.fake.invocations().into_iter().find(|invocation| {
        invocation
            .program()
            .to_string_lossy()
            .ends_with("gradlew.bat")
    });
    assert!(wrapper.is_some(), "the batch wrapper ran");
}

#[test]
fn no_adb_is_setup_and_runs_nothing() {
    let machine = Machine::new(Os::Linux);
    let mut bare = Machine::new(Os::Linux);
    bare.fake.remove(&machine.adb());
    assert_failure(
        go(&bare, &options(None)).0,
        Outcome::Setup,
        "adb is not in the SDK's platform-tools or on PATH; framebind doctor shows how to \
         install it",
    );
    assert!(bare.runs().is_empty());
}

#[test]
fn a_failing_adb_devices_is_a_step_failure() {
    let mut machine = Machine::new(Os::Linux);
    let adb = machine.text(&machine.adb());
    machine
        .fake
        .replace_answer(&adb, &["devices"], exited(1, ""));
    assert_failure(
        go(&machine, &options(None)).0,
        Outcome::StepFailed,
        "adb devices failed",
    );
}

#[test]
fn an_app_that_cannot_build_is_refused_before_adb() {
    let mut machine = Machine::new(Os::Linux);
    machine.fake.current_folder("/elsewhere");
    let (result, said) = go(&machine, &options(None));
    assert_eq!(result.expect_err("no app").outcome(), Outcome::Setup);
    assert!(said.is_empty());
    assert!(machine.runs().is_empty());
}

#[test]
fn what_the_device_prints_is_never_echoed() {
    let secret = "ZZ-device-text-ZZ";
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    let mut resolve = RESOLVE.to_vec();
    resolve.push(ID);
    on_device(
        &mut machine,
        SERIAL,
        &resolve,
        exited(0, &format!("{secret}/x y\n")),
    );
    let failure = go(&machine, &options(None)).0.expect_err("refused");
    assert!(!failure.to_string().contains(secret));
    let mut machine = one_device(Os::Linux, "arm64-v8a");
    on_device(
        &mut machine,
        SERIAL,
        &["shell", "am", "start", "-n", COMPONENT],
        exited(0, &format!("Error: {secret}\n")),
    );
    let failure = go(&machine, &options(None)).0.expect_err("refused");
    assert!(!failure.to_string().contains(secret));
}
