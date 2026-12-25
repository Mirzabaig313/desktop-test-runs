//! `run ios`, `ios-sim` and `mac` on a fake Mac: the build's calls first, then what each platform
//! does with the app, every exit code and the refusals before any tool runs. No simulator, no
//! iPhone and no app run: every tool of the run is a fixture, and `devicectl`'s and `simctl`'s
//! forms are those their help prints (the plan's notes name them).

use super::steps::{
    ENTITLEMENTS_FILE, PROFILE_FILE, Step, ios_profile_steps, mac_steps, simulator_steps,
};
use super::{Mac, path, run_options};
use crate::arguments::{Platform, Profile, RunOptions};
use crate::exit::Outcome;
use crate::system::fake::RunMode;
use crate::system::{Captured, Invocation, Os};

const LOG: &str = "/usr/bin/log";
const XCRUN: &str = "/usr/bin/xcrun";
const MAC_EXECUTABLE: &str = "/work/hello/target/apple/mac/hello.app/Contents/MacOS/hello";
const SIM_BUNDLE: &str = "/work/hello/target/apple/ios-sim/hello.app";
const IOS_BUNDLE: &str = "/work/hello/target/apple/ios/Payload/hello.app";
const APP_ID: &str = "com.example.hello-app";
const UDID: &str = "11111111-2222-3333-4444-555555555555";
const OTHER_UDID: &str = "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE";
const IDENTITY: &str = "ZZ Marker: Jane Doe (TEAMMARK42)";
const DEVICE: &str = "Jane's iPhone";
const PREDICATE: &str = "subsystem == \"dev.framebind.host\" AND process == \"hello\"";

fn ok() -> Captured {
    Captured::exited(0, "", "")
}

/// The arguments of `log stream` for the app, the same on the Mac and in the simulator.
fn log_stream() -> Vec<&'static str> {
    vec![
        "stream",
        "--level",
        "info",
        "--style",
        "compact",
        "--predicate",
        PREDICATE,
    ]
}

/// The calls a list of fixture steps stands for, as [`calls_after`] reads them.
fn calls_of(steps: &[Step]) -> Vec<(String, Vec<String>)> {
    steps
        .iter()
        .map(|each| (each.program.clone(), each.args.clone()))
        .collect()
}

/// The program and arguments of each invocation after the first `count`.
fn calls_after(mac: &Mac, count: usize) -> Vec<(String, Vec<String>)> {
    mac.fake
        .invocations()
        .iter()
        .skip(count)
        .map(|each| {
            (
                each.program().to_string_lossy().into_owned(),
                each.arguments()
                    .iter()
                    .map(|argument| argument.to_string_lossy().into_owned())
                    .collect(),
            )
        })
        .collect()
}

fn call(program: &str, arguments: &[&str]) -> (String, Vec<String>) {
    (
        program.to_owned(),
        arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect(),
    )
}

// ---- run mac ----

/// A Mac with a good Mac build and the answers of the log and the app.
fn mac_machine(release: bool, app: Captured, log: Captured) -> Mac {
    let mut mac = Mac::new();
    mac.install(&mac_steps(release));
    mac.fake.answer(LOG, &log_stream(), log);
    mac.fake.answer(MAC_EXECUTABLE, &[], app);
    mac
}

#[test]
fn run_mac_builds_then_follows_log_and_app() {
    let mac = mac_machine(false, ok(), ok());
    let build_calls = mac_steps(false).len();
    let (outcome, console) = mac.launch(&run_options(Platform::Mac), false);
    assert_eq!(outcome, Ok(()), "{}", console.out());
    assert_eq!(
        calls_after(&mac, 0)[..build_calls],
        calls_of(&mac_steps(false))
    );
    assert_eq!(
        calls_after(&mac, build_calls),
        [call(LOG, &log_stream()), call(MAC_EXECUTABLE, &[]),],
        "the log starts first"
    );
    let modes: Vec<RunMode> = mac.fake.recorded().iter().map(|(mode, _)| *mode).collect();
    assert_eq!(
        &modes[build_calls..],
        [RunMode::Followed, RunMode::Followed]
    );
    assert!(
        console.out().ends_with(
            "APP: /work/hello/target/apple/mac/hello.app\n\
             Starting hello and following its log (subsystem dev.framebind.host); Ctrl-C ends both.\n"
        ),
        "{}",
        console.out()
    );
}

#[test]
fn the_mac_app_starts_in_the_apps_folder() {
    let mac = mac_machine(false, ok(), ok());
    let (outcome, _) = mac.launch(&run_options(Platform::Mac), false);
    assert_eq!(outcome, Ok(()));
    let started = mac.fake.invocations().pop().expect("the app started");
    assert_eq!(started.folder(), path("/work/hello"));
    assert!(started.variables_set().is_empty());
}

#[test]
fn a_release_run_builds_release() {
    let mac = mac_machine(true, ok(), ok());
    let mut options = run_options(Platform::Mac);
    options.profile = Profile::Release;
    let (outcome, console) = mac.launch(&options, false);
    assert_eq!(outcome, Ok(()), "{}", console.out());
    assert!(mac.ran().join("\n").contains(" --release --message-format"));
}

#[test]
fn an_app_that_ends_with_zero_is_done() {
    let mac = mac_machine(false, Captured::exited(0, "", ""), ok());
    assert_eq!(mac.launch(&run_options(Platform::Mac), false).0, Ok(()));
}

#[test]
fn an_app_that_fails_is_exit_one() {
    let mac = mac_machine(false, Captured::exited(3, "", ""), ok());
    let failure = mac
        .launch(&run_options(Platform::Mac), false)
        .0
        .expect_err("the app failed");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(failure.to_string(), "the app ended with exit code 3");
}

#[test]
fn a_log_that_ends_first_is_exit_one() {
    let mac = mac_machine(false, ok(), Captured::exited(2, "", ""));
    let failure = mac
        .launch(&run_options(Platform::Mac), false)
        .0
        .expect_err("the log failed");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(
        failure.to_string(),
        "log stream ended with exit code 2 before the app did, and the app was stopped"
    );
}

#[test]
fn a_failed_build_follows_nothing() {
    let steps = mac_steps(false);
    let mut mac = Mac::new();
    let cargo = steps
        .iter()
        .position(|each| each.program.ends_with("cargo"))
        .expect("the route runs cargo");
    let mut broken = steps[..=cargo].to_vec();
    broken[cargo] = broken[cargo].clone().fails();
    mac.install(&broken);
    let (outcome, _) = mac.launch(&run_options(Platform::Mac), false);
    assert_eq!(
        outcome.expect_err("cargo failed").outcome(),
        Outcome::StepFailed
    );
    assert!(
        mac.fake
            .recorded()
            .iter()
            .all(|(mode, _)| *mode != RunMode::Followed),
        "nothing was followed"
    );
}

#[test]
fn verbose_shows_the_log_and_app_calls() {
    let mac = mac_machine(false, ok(), ok());
    let (outcome, console) = mac.launch(&run_options(Platform::Mac), true);
    assert_eq!(outcome, Ok(()));
    let shown = console.err();
    assert!(
        shown.contains(&format!("{LOG} stream --level info --style compact")),
        "{shown}"
    );
    assert!(shown.contains(&format!("{MAC_EXECUTABLE}\n")), "{shown}");
}

#[test]
fn a_missing_log_tool_stops_before_the_build() {
    let mut mac = Mac::new();
    mac.fake.remove(&path(LOG));
    let (outcome, console) = mac.launch(&run_options(Platform::Mac), false);
    let failure = outcome.expect_err("log is missing");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.to_string(),
        "log is not on PATH; framebind doctor shows what an Apple build needs"
    );
    assert!(mac.ran().is_empty());
    assert_eq!(console.out(), "");
}

#[test]
fn the_predicate_names_the_shells_subsystem() {
    let shell = include_str!(
        "../../create/templates/apple/FramebindHost/Sources/FramebindHost/Common/HostLog.swift"
    );
    assert!(
        shell.contains("Logger(subsystem: \"dev.framebind.host\""),
        "the shell's subsystem changed"
    );
}

// ---- every platform ----

#[test]
fn off_a_mac_every_run_exits_two() {
    for os in [Os::Linux, Os::Windows] {
        let mac = Mac::on(os);
        for platform in [Platform::Ios, Platform::IosSim, Platform::Mac] {
            let mut options = run_options(platform);
            if platform == Platform::Ios {
                options.sign = Some(IDENTITY.to_owned());
                options.provisioning_profile = Some(path(PROFILE_FILE));
                options.device = Some(DEVICE.to_owned());
            }
            let failure = mac.launch(&options, false).0.expect_err("refused");
            assert_eq!(failure.outcome(), Outcome::Setup, "{os:?} {platform:?}");
            assert_eq!(
                failure.to_string(),
                "Apple builds need a Mac with Xcode; framebind doctor shows what is missing"
            );
        }
        assert!(mac.ran().is_empty(), "{os:?}: a tool ran");
    }
}

#[test]
fn an_apple_run_never_reads_anything_android() {
    let mut mac = mac_machine(false, ok(), ok());
    mac.fake.variable("ANDROID_SERIAL", "not a serial!");
    mac.fake.variable("ANDROID_HOME", "/nowhere");
    mac.fake.file(
        &path("/work/hello/framebind-app.properties"),
        b"\x00 broken",
    );
    let (outcome, _) = mac.launch(&run_options(Platform::Mac), false);
    assert_eq!(outcome, Ok(()));
    assert!(
        mac.fake
            .reads()
            .iter()
            .all(|read| !read.to_string_lossy().contains("framebind-app.properties")),
        "an Android file was read"
    );
}

// ---- run ios-sim ----

const BOOTED_ONE: &str = "== Devices ==\n-- iOS 26.1 --\n    iPhone 17 Pro (11111111-2222-3333-4444-555555555555) (Booted)\n";
const BOOTED_TWO: &str = "== Devices ==\n-- iOS 26.1 --\n    iPhone 17 Pro (11111111-2222-3333-4444-555555555555) (Booted)\n    iPad Air (AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE) (Booted)\n";
const BOOTED_NONE: &str = "== Devices ==\n";

fn list_booted() -> Vec<&'static str> {
    vec!["simctl", "list", "devices", "booted"]
}

/// The calls `run ios-sim` makes after the build, for the simulator `udid`.
fn simulator_calls(udid: &str) -> Vec<(String, Vec<String>)> {
    let predicate = PREDICATE;
    vec![
        call(XCRUN, &["simctl", "install", udid, SIM_BUNDLE]),
        call(
            XCRUN,
            &[
                "simctl",
                "launch",
                "--terminate-running-process",
                udid,
                APP_ID,
            ],
        ),
        call(
            XCRUN,
            &[
                "simctl",
                "spawn",
                udid,
                "log",
                "stream",
                "--level",
                "info",
                "--style",
                "compact",
                "--predicate",
                predicate,
            ],
        ),
    ]
}

/// A Mac with a good simulator build, the booted list `listing`, and every simctl call of a run
/// for `udid` answered with `answer`.
fn simulator_machine(listing: &str, udid: &str, answer: &Captured) -> Mac {
    let mut mac = Mac::new();
    mac.install(&simulator_steps(false));
    mac.fake
        .answer(XCRUN, &list_booted(), Captured::exited(0, listing, ""));
    for (program, arguments) in simulator_calls(udid) {
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        mac.fake.answer(&program, &arguments, answer.clone());
    }
    mac
}

#[test]
fn run_ios_sim_installs_launches_and_follows() {
    let mac = simulator_machine(BOOTED_ONE, UDID, &ok());
    let build_calls = simulator_steps(false).len();
    let (outcome, console) = mac.launch(&run_options(Platform::IosSim), false);
    assert_eq!(outcome, Ok(()), "{}", console.out());
    // The list is asked before the build, so the build's calls follow it.
    let all = calls_after(&mac, 0);
    assert_eq!(all[0], call(XCRUN, &list_booted()));
    assert_eq!(all[1..=build_calls], calls_of(&simulator_steps(false)));
    assert_eq!(all[build_calls + 1..], simulator_calls(UDID));
    assert!(
        console.out().ends_with(
            "ZIP: /work/hello/target/apple/ios-sim/hello.zip\nok install\nok launch\n\
             Following the log of the app (subsystem dev.framebind.host); Ctrl-C ends it.\n"
        ),
        "{}",
        console.out()
    );
}

/// The calls of the recorded runs that ran in `mode`, in order.
fn calls_in(mac: &Mac, mode: RunMode) -> Vec<Invocation> {
    mac.fake
        .recorded()
        .into_iter()
        .filter(|(each, _)| *each == mode)
        .map(|(_, invocation)| invocation)
        .collect()
}

#[test]
fn simulator_calls_run_on_the_terminal() {
    let mac = simulator_machine(BOOTED_ONE, UDID, &ok());
    assert_eq!(mac.launch(&run_options(Platform::IosSim), false).0, Ok(()));
    let streamed = calls_in(&mac, RunMode::Streamed);
    assert_eq!(streamed.len(), 2, "the install and the launch");
    // The log is the one call that outlives the others, so it runs under the guard.
    let supervised = calls_in(&mac, RunMode::Supervised);
    assert_eq!(supervised.len(), 1, "the log");
    assert!(supervised[0].arguments().iter().any(|word| word == "spawn"));
    assert!(
        streamed
            .iter()
            .chain(&supervised)
            .all(|each| !each.reads_input())
    );
}

#[test]
fn run_ios_sim_boots_nothing() {
    let mut mac = Mac::new();
    mac.fake
        .answer(XCRUN, &list_booted(), Captured::exited(0, BOOTED_NONE, ""));
    let (outcome, console) = mac.launch(&run_options(Platform::IosSim), false);
    let failure = outcome.expect_err("no simulator is booted");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.to_string(),
        "no iOS Simulator is booted; boot one (open -a Simulator, or xcrun simctl boot <name>) \
         and run this again"
    );
    assert_eq!(console.out(), "", "the build did not start");
    assert_eq!(calls_after(&mac, 0), [call(XCRUN, &list_booted())]);
}

#[test]
fn several_booted_simulators_need_a_choice() {
    let mut mac = Mac::new();
    mac.fake
        .answer(XCRUN, &list_booted(), Captured::exited(0, BOOTED_TWO, ""));
    let failure = mac
        .launch(&run_options(Platform::IosSim), false)
        .0
        .expect_err("two are booted");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.to_string(),
        "more than one iOS Simulator is booted; choose one with --device <udid> \
         (xcrun simctl list devices booted shows them)"
    );
    assert_eq!(mac.ran().len(), 1, "nothing ran after the list");
}

#[test]
fn a_device_picks_one_booted_simulator() {
    let mac = simulator_machine(BOOTED_TWO, OTHER_UDID, &ok());
    let mut options = run_options(Platform::IosSim);
    options.device = Some(OTHER_UDID.to_lowercase());
    let (outcome, console) = mac.launch(&options, false);
    assert_eq!(outcome, Ok(()), "{}", console.out());
    let all = calls_after(&mac, 0);
    assert!(all.contains(&simulator_calls(OTHER_UDID)[0]), "{all:?}");
}

#[test]
fn a_simulator_not_booted_is_refused() {
    let mut mac = Mac::new();
    mac.fake
        .answer(XCRUN, &list_booted(), Captured::exited(0, BOOTED_ONE, ""));
    let mut options = run_options(Platform::IosSim);
    options.device = Some(OTHER_UDID.to_owned());
    let failure = mac.launch(&options, false).0.expect_err("not booted");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.to_string(),
        "the simulator --device names is not booted; xcrun simctl list devices booted shows \
         the booted ones"
    );
    assert!(!failure.to_string().contains(OTHER_UDID));
}

#[test]
fn a_non_udid_device_is_exit_64() {
    let mac = Mac::new();
    let mut options = run_options(Platform::IosSim);
    options.device = Some("iPhone 17 Pro".to_owned());
    let failure = mac.launch(&options, false).0.expect_err("not a UDID");
    assert_eq!(failure.outcome(), Outcome::BadArguments);
    assert_eq!(
        failure.to_string(),
        "--device takes a simulator's UDID for ios-sim (xcrun simctl list devices booted shows it)"
    );
    assert!(mac.ran().is_empty());
}

#[test]
fn a_failed_simulator_list_is_exit_one() {
    let mut mac = Mac::new();
    mac.fake.answer(
        XCRUN,
        &list_booted(),
        Captured::exited(1, "", "CoreSimulator is not running"),
    );
    let failure = mac
        .launch(&run_options(Platform::IosSim), false)
        .0
        .expect_err("the list failed");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(failure.to_string(), "xcrun simctl list failed");
}

#[test]
fn a_failed_simulator_call_is_exit_one() {
    for (failing, sentence) in [
        (0, "xcrun simctl install failed; its message is above"),
        (1, "xcrun simctl launch failed; its message is above"),
        (2, "the log of the simulator ended with an error"),
    ] {
        let mut mac = simulator_machine(BOOTED_ONE, UDID, &ok());
        let (program, arguments) = simulator_calls(UDID).remove(failing);
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        mac.fake
            .replace_answer(&program, &arguments, Captured::exited(1, "", ""));
        let failure = mac
            .launch(&run_options(Platform::IosSim), false)
            .0
            .expect_err("a call failed");
        assert_eq!(failure.outcome(), Outcome::StepFailed, "{failing}");
        assert_eq!(failure.to_string(), sentence);
    }
}

#[test]
fn the_list_parser_reads_booted_udids() {
    use crate::apple::launch::booted_simulators;
    let lines = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(
        booted_simulators(&lines(BOOTED_TWO)),
        [UDID.to_owned(), OTHER_UDID.to_owned()]
    );
    assert!(booted_simulators(&lines(BOOTED_NONE)).is_empty());
    for odd in [
        "    iPhone (not-a-udid) (Booted)",
        "    iPhone (11111111-2222-3333-4444-555555555555) (Shutdown)",
        "    iPhone 11111111-2222-3333-4444-555555555555 (Booted)",
        "(11111111-2222-3333-4444-55555555555) (Booted)",
        "",
    ] {
        assert!(booted_simulators(&lines(odd)).is_empty(), "{odd}");
    }
}

#[test]
fn only_ios_simulators_are_targets() {
    use crate::apple::launch::booted_simulators;
    let lines = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
    // Only the iOS sections count: a booted Watch, TV or Vision simulator is no target of the run.
    let mixed = format!(
        "== Devices ==\n-- watchOS 11.0 --\n    Apple Watch ({OTHER_UDID}) (Booted)\n-- tvOS 26.0 --\n    \
         Apple TV ({OTHER_UDID}) (Booted)\n-- visionOS 26.0 --\n    Vision ({OTHER_UDID}) (Booted)\n\
         -- iOS 26.1 --\n    iPhone ({UDID}) (Booted)\n-- Unavailable: com.apple.x --\n    Old \
         ({OTHER_UDID}) (Booted)\n"
    );
    assert_eq!(booted_simulators(&lines(&mixed)), [UDID.to_owned()]);
    let headerless = format!("    iPhone ({UDID}) (Booted)\n");
    assert!(booted_simulators(&lines(&headerless)).is_empty());
}

// ---- run ios ----

fn device_options() -> RunOptions {
    RunOptions {
        platform: Platform::Ios,
        sign: Some(IDENTITY.to_owned()),
        provisioning_profile: Some(path(PROFILE_FILE)),
        device: Some(DEVICE.to_owned()),
        ..RunOptions::default()
    }
}

fn device_install() -> (String, Vec<String>) {
    call(
        XCRUN,
        &[
            "devicectl",
            "device",
            "install",
            "app",
            "--device",
            DEVICE,
            IOS_BUNDLE,
        ],
    )
}

fn device_launch() -> (String, Vec<String>) {
    call(
        XCRUN,
        &[
            "devicectl",
            "device",
            "process",
            "launch",
            "--device",
            DEVICE,
            "--terminate-existing",
            "--console",
            APP_ID,
        ],
    )
}

fn device_machine(install: Captured, launch: Captured) -> Mac {
    let mut mac = Mac::new();
    mac.fake.file(&path(PROFILE_FILE), b"PROFILE-BYTES");
    mac.fake.watch(&path(ENTITLEMENTS_FILE));
    mac.install(&ios_profile_steps(
        &format!("TEAMMARK42.{APP_ID}"),
        IDENTITY,
    ));
    for ((program, arguments), answer) in [(device_install(), install), (device_launch(), launch)] {
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        mac.fake.answer(&program, &arguments, answer);
    }
    mac
}

#[test]
fn run_ios_installs_and_launches_with_console() {
    let mac = device_machine(ok(), ok());
    let build_calls = ios_profile_steps(&format!("TEAMMARK42.{APP_ID}"), IDENTITY).len();
    let (outcome, console) = mac.launch(&device_options(), false);
    assert_eq!(outcome, Ok(()), "{}", console.out());
    let profile_steps = ios_profile_steps(&format!("TEAMMARK42.{APP_ID}"), IDENTITY);
    assert_eq!(
        calls_after(&mac, 0)[..build_calls],
        calls_of(&profile_steps)
    );
    assert_eq!(
        calls_after(&mac, build_calls),
        [device_install(), device_launch()]
    );
    assert!(
        console.out().ends_with(
            "IPA: /work/hello/target/apple/ios/hello.ipa\nok install\n\
             Starting the app on the iPhone; its standard output and error follow; Ctrl-C ends it.\n"
        ),
        "{}",
        console.out()
    );
}

#[test]
fn an_ad_hoc_iphone_run_is_refused_first() {
    let mac = Mac::new();
    let mut options = device_options();
    options.sign = None;
    options.provisioning_profile = None;
    let (outcome, console) = mac.launch(&options, false);
    let failure = outcome.expect_err("a device refuses an ad-hoc app");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.to_string(),
        "an iPhone runs only a signed app, and an ad-hoc build is refused: give --sign <identity> \
         and --profile <file> (a development identity and a provisioning profile that lists \
         this iPhone)"
    );
    assert!(mac.ran().is_empty());
    assert_eq!(console.out(), "");
}

#[test]
fn a_run_without_a_device_says_how() {
    let mac = Mac::new();
    let mut options = device_options();
    options.device = None;
    let failure = mac.launch(&options, false).0.expect_err("no device named");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.to_string(),
        "run ios needs --device <name or identifier of the iPhone>; xcrun devicectl list devices \
         shows them"
    );
    assert!(mac.ran().is_empty());
}

#[test]
fn an_option_like_device_is_refused() {
    let long = "x".repeat(129);
    for device in ["", "-rf", "--json-output", "a\nb", "a\u{7}b", long.as_str()] {
        let mac = Mac::new();
        let mut options = device_options();
        options.device = Some(device.to_owned());
        let failure = mac.launch(&options, false).0.expect_err("refused");
        assert_eq!(failure.outcome(), Outcome::BadArguments, "{device:?}");
        assert_eq!(
            failure.to_string(),
            "--device takes the name or the identifier of an iPhone"
        );
        assert!(mac.ran().is_empty());
    }
}

#[test]
fn a_device_name_is_one_argument() {
    let mac = device_machine(ok(), ok());
    assert_eq!(mac.launch(&device_options(), false).0, Ok(()));
    let install = mac
        .fake
        .invocations()
        .into_iter()
        .find(|each| {
            each.arguments()
                .iter()
                .any(|argument| argument == "install")
        })
        .expect("the install ran");
    assert!(
        install
            .arguments()
            .iter()
            .any(|argument| argument == DEVICE)
    );
}

#[test]
fn device_calls_run_on_the_terminal() {
    let mac = device_machine(ok(), ok());
    assert_eq!(mac.launch(&device_options(), false).0, Ok(()));
    let streamed = calls_in(&mac, RunMode::Streamed);
    assert_eq!(streamed.len(), 1, "the install");
    // The launch with the console runs until the app ends, so it runs under the guard.
    let supervised = calls_in(&mac, RunMode::Supervised);
    assert_eq!(supervised.len(), 1, "the launch");
    assert!(
        supervised[0]
            .arguments()
            .iter()
            .any(|word| word == "--console")
    );
    assert!(
        streamed
            .iter()
            .chain(&supervised)
            .all(|each| !each.reads_input())
    );
}

#[test]
fn a_failed_device_call_is_exit_one() {
    for (install, launch, sentence) in [
        (
            Captured::exited(1, "", ""),
            ok(),
            "devicectl install failed; its message is above (the iPhone must be unlocked, trust \
             this Mac, have Developer Mode on and be in the provisioning profile)",
        ),
        (
            ok(),
            Captured::exited(1, "", ""),
            "devicectl launch ended with an error; its message is above",
        ),
    ] {
        let mac = device_machine(install, launch);
        let failure = mac.launch(&device_options(), false).0.expect_err("failed");
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        assert_eq!(failure.to_string(), sentence);
        for text in [IDENTITY, DEVICE, "TEAMMARK42"] {
            assert!(!failure.to_string().contains(text), "{text}");
        }
    }
}

#[test]
fn no_output_holds_the_identity_or_device() {
    let mac = device_machine(ok(), ok());
    let (outcome, console) = mac.launch(&device_options(), false);
    assert_eq!(outcome, Ok(()));
    let said = format!("{}{}", console.out(), console.err());
    for text in [IDENTITY, DEVICE, "TEAMMARK42", "Jane"] {
        assert!(!said.contains(text), "{text}");
    }
}

#[test]
fn a_simulator_or_mac_run_runs_no_devicectl() {
    for (platform, mac) in [
        (Platform::Mac, mac_machine(false, ok(), ok())),
        (Platform::IosSim, simulator_machine(BOOTED_ONE, UDID, &ok())),
    ] {
        assert_eq!(mac.launch(&run_options(platform), false).0, Ok(()));
        assert!(
            mac.ran().iter().all(|line| !line.contains("devicectl")),
            "{platform:?}"
        );
    }
}
