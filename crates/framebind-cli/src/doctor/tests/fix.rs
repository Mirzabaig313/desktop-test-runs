//! `doctor --fix` through the fake system: what it offers for each failed row, the one
//! question, the runs in order, the checks run again, and every refusal.

use std::cell::RefCell;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::Machine;
use crate::arguments::DoctorOptions;
use crate::doctor::doctor;
use crate::doctor::fix::package_install;
use crate::exit::{Failure, Outcome};
use crate::pins::{ANDROID_TARGETS, CARGO_NDK_VERSION, NDK_VERSION, RUST_VERSION};
use crate::system::fake::{FakeSystem, RunMode};
use crate::system::{
    Captured, ErrorTo, Followed, Invocation, Os, SharedMode, Status, System, is_batch_safe,
};
use crate::tools::batch_name;

const FIX: DoctorOptions = DoctorOptions {
    fix: true,
    offline: true,
};

/// The question `--fix` asks once.
const PROMPT: &str = "Run these commands? [y/N] ";

/// The sentence when no failed row has a command `--fix` runs.
const NOTHING: &str = "nothing doctor --fix can install\n";

/// The line under a listing that runs the `sdkmanager` of the SDK `ANDROID_HOME` names.
const FROM_ANDROID_HOME: &str = "sdkmanager is the one in the SDK that ANDROID_HOME names\n";

/// The line when the licence row holds back the missing SDK packages.
const LICENCES_FIRST: &str = "the missing SDK packages need the licences first: run sdkmanager \
                              --licenses, then framebind doctor --fix again\n";

/// What one `doctor --fix` printed on standard output, and how it ended.
struct FixRun {
    printed: String,
    result: Result<(), Failure>,
}

fn fix_on(system: &dyn System) -> FixRun {
    let mut printed = String::new();
    let result = doctor(&FIX, false, system, &mut |text| {
        printed.push_str(text);
        Ok(())
    });
    FixRun { printed, result }
}

/// The runs `--fix` streamed, in order; the checks' runs are captured, never streamed.
fn streamed(fake: &FakeSystem) -> Vec<Invocation> {
    fake.recorded()
        .into_iter()
        .filter(|(mode, _)| *mode == RunMode::Streamed)
        .map(|(_, invocation)| invocation)
        .collect()
}

fn words(invocation: &Invocation) -> Vec<String> {
    invocation
        .arguments()
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect()
}

fn ok() -> Captured {
    Captured::exited(0, "", "")
}

fn target_list() -> [&'static str; 5] {
    ["target", "list", "--installed", "--toolchain", RUST_VERSION]
}

/// `rustup target add` of the pinned toolchain for `targets`.
fn target_add(targets: &[&'static str]) -> Vec<&'static str> {
    let mut words = vec!["target", "add", "--toolchain", RUST_VERSION];
    words.extend_from_slice(targets);
    words
}

/// The targets a new pinned toolchain gets, written out: Android's, and on a Mac Apple's too.
const LINUX_TARGETS: [&str; 2] = ["aarch64-linux-android", "x86_64-linux-android"];
const MAC_TARGETS: [&str; 5] = [
    "aarch64-linux-android",
    "x86_64-linux-android",
    "aarch64-apple-ios",
    "aarch64-apple-ios-sim",
    "aarch64-apple-darwin",
];

/// The list for `os`: the Mac's has the Apple targets, the others' do not.
fn toolchain_targets(os: Os) -> &'static [&'static str] {
    if os == Os::MacOs {
        &MAC_TARGETS
    } else {
        &LINUX_TARGETS
    }
}

fn cargo_ndk_install() -> [&'static str; 5] {
    [
        "install",
        "cargo-ndk",
        "--version",
        CARGO_NDK_VERSION,
        "--locked",
    ]
}

fn ndk_package() -> String {
    format!("ndk;{NDK_VERSION}")
}

impl Machine {
    /// Queues `captured` after the answers already queued for `program` and `arguments`.
    fn then_answer(&mut self, program: &Path, arguments: &[&str], captured: Captured) {
        let program = program.to_str().expect("a test path is UTF-8").to_owned();
        self.fake.answer(&program, arguments, captured);
    }

    /// The pinned toolchain lacks its second Android target; `rustup target add` of it succeeds.
    fn lack_second_target(&mut self) {
        let rustup = self.rustup();
        let first = format!("{}\n{}", ANDROID_TARGETS[0], self.own_lines());
        self.answer(&rustup, &target_list(), 0, &first, "");
        self.then_answer(&rustup, &target_add(&ANDROID_TARGETS[1..]), ok());
    }

    /// The checks run after the fixes find both targets.
    fn both_targets_after_fixes(&mut self) {
        let rustup = self.rustup();
        let both = format!("{}\n{}", ANDROID_TARGETS.join("\n"), self.own_lines());
        self.then_answer(&rustup, &target_list(), Captured::exited(0, &both, ""));
    }

    /// The targets a listing holds beside Android's, one per line: Apple's on a Mac, the MSVC one
    /// on Windows, none on Linux.
    fn own_lines(&self) -> String {
        match self.os {
            Os::MacOs => "aarch64-apple-ios\naarch64-apple-ios-sim\naarch64-apple-darwin\n",
            Os::Windows => "x86_64-pc-windows-msvc\n",
            Os::Linux => "",
        }
        .to_owned()
    }

    /// The pinned toolchain is not installed; installing it and its targets succeeds.
    fn lack_toolchain(&mut self) {
        let rustup = self.rustup();
        let list = "stable-aarch64-apple-darwin (active, default)\n";
        self.answer(&rustup, &["toolchain", "list"], 0, list, "");
        self.then_answer(&rustup, &["toolchain", "install", RUST_VERSION], ok());
        self.then_answer(&rustup, &target_add(toolchain_targets(self.os)), ok());
    }

    /// cargo-ndk is not beside cargo; installing it succeeds.
    fn lack_cargo_ndk(&mut self) {
        let cargo_ndk = self.tool(&self.cargo_bin.clone(), "cargo-ndk");
        self.fake.remove(&cargo_ndk);
        let cargo = self.cargo();
        self.then_answer(&cargo, &cargo_ndk_install(), ok());
    }

    fn sdkmanager(&self) -> PathBuf {
        self.sdk
            .join("cmdline-tools")
            .join("latest")
            .join("bin")
            .join(batch_name(self.os, "sdkmanager"))
    }

    /// The NDK is not in the SDK; installing it with `sdkmanager` succeeds.
    fn lack_ndk(&mut self) {
        let ndk = self.sdk.join("ndk");
        self.fake.remove(&ndk);
        let sdkmanager = self.sdkmanager();
        self.then_answer(&sdkmanager, &[&ndk_package()], ok());
    }

    fn lack_licences(&mut self) {
        let licences = self.sdk.join("licenses");
        self.fake.remove(&licences);
    }
}

/// The system port over the fake, recording when the answer is read and when a command is
/// started, so a test sees what was printed before the question. It can also fail the read of
/// the answer, or every start of a command, as the real port fails when standard input cannot
/// be read or a program cannot start.
struct Watched<'a> {
    fake: &'a FakeSystem,
    events: &'a RefCell<Vec<&'static str>>,
    read_fails: bool,
    start_fails: bool,
}

impl<'a> Watched<'a> {
    fn new(fake: &'a FakeSystem, events: &'a RefCell<Vec<&'static str>>) -> Self {
        Self {
            fake,
            events,
            read_fails: false,
            start_fails: false,
        }
    }
}

impl System for Watched<'_> {
    fn os(&self) -> Os {
        self.fake.os()
    }

    fn var(&self, name: &str) -> Option<OsString> {
        self.fake.var(name)
    }

    fn current_dir(&self) -> io::Result<PathBuf> {
        self.fake.current_dir()
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.fake.read(path)
    }

    fn resolve(&self, path: &Path) -> io::Result<PathBuf> {
        self.fake.resolve(path)
    }

    fn exists(&self, path: &Path) -> bool {
        self.fake.exists(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.fake.is_file(path)
    }

    fn is_executable(&self, path: &Path) -> bool {
        self.fake.is_executable(path)
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<OsString>> {
        self.fake.list_dir(path)
    }

    fn run(&self, invocation: &Invocation) -> io::Result<Captured> {
        self.fake.run(invocation)
    }

    fn capture_output(&self, invocation: &Invocation) -> io::Result<Captured> {
        self.fake.capture_output(invocation)
    }

    fn run_lines(
        &self,
        invocation: &Invocation,
        error: ErrorTo,
        each: &mut dyn FnMut(&str),
    ) -> io::Result<Captured> {
        self.fake.run_lines(invocation, error, each)
    }

    fn run_lines_within(
        &self,
        invocation: &Invocation,
        limit_ms: Option<u32>,
        each: &mut dyn FnMut(&str),
    ) -> io::Result<Status> {
        self.fake.run_lines_within(invocation, limit_ms, each)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.fake.file_size(path)
    }

    fn read_at(&self, path: &Path, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        self.fake.read_at(path, offset, length)
    }

    fn copy_file(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.fake.copy_file(from, to)
    }

    fn follow(&self, app: &Invocation, log: &Invocation) -> io::Result<Followed> {
        self.fake.follow(app, log)
    }

    fn supervise(&self, tool: &Invocation) -> io::Result<Status> {
        self.fake.supervise(tool)
    }

    fn start_server(&self, invocation: &Invocation) -> io::Result<Status> {
        self.fake.start_server(invocation)
    }

    fn stream(&self, invocation: &Invocation) -> io::Result<Status> {
        self.events.borrow_mut().push("ran");
        if self.start_fails {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        self.fake.stream(invocation)
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.fake.write(path, bytes)
    }

    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.fake.replace(path, bytes)
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.fake.write_new(path, bytes)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.fake.create_dir_all(path)
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        self.fake.remove_dir_all(path)
    }

    fn write_private(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.fake.write_private(path, bytes)
    }

    fn make_work_folder(&self, path: &Path) -> io::Result<PathBuf> {
        self.fake.make_work_folder(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.fake.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.fake.remove_file(path)
    }

    fn set_executable(&self, path: &Path) -> io::Result<()> {
        self.fake.set_executable(path)
    }

    fn set_mode(&self, path: &Path, mode: SharedMode) -> io::Result<()> {
        self.fake.set_mode(path, mode)
    }

    fn read_line(&self) -> io::Result<Option<String>> {
        self.events.borrow_mut().push("read");
        if self.read_fails {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        self.fake.read_line()
    }

    fn pause(&self, duration: Duration) {
        self.fake.pause(duration);
    }
}

#[test]
fn fix_lists_commands_before_asking() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_second_target();
    machine.both_targets_after_fixes();
    machine.fake.input("y");
    let events = RefCell::new(Vec::new());
    let watched = Watched::new(&machine.fake, &events);
    let command = format!(
        "rustup target add --toolchain {RUST_VERSION} {}",
        ANDROID_TARGETS[1]
    );
    let mut printed = String::new();
    let result = doctor(&FIX, false, &watched, &mut |text| {
        if text.contains(&format!("  {command}\n")) {
            events.borrow_mut().push("listed");
        }
        if text == PROMPT {
            events.borrow_mut().push("asked");
        }
        printed.push_str(text);
        Ok(())
    });
    assert_eq!(result, Ok(()), "{printed}");
    assert_eq!(*events.borrow(), ["listed", "asked", "read", "ran"]);
    // The listing names the tool and its arguments, never a folder of this machine.
    assert!(!printed.contains("/Users/me"), "{printed}");
}

#[test]
fn a_closed_output_before_asking_runs_nothing() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_second_target();
    machine.fake.input("y");
    let events = RefCell::new(Vec::new());
    let watched = Watched::new(&machine.fake, &events);
    // The reader of standard output closed it (`doctor --fix | head`): the listing is the
    // first write that fails, and the question is never asked.
    let mut printed = String::new();
    let result = doctor(&FIX, false, &watched, &mut |text| {
        if text.starts_with("framebind doctor --fix runs these commands") {
            return Err(Failure::output_closed());
        }
        printed.push_str(text);
        Ok(())
    });
    assert_eq!(result, Err(Failure::output_closed()));
    // The report was written; the listing was the write that failed.
    assert!(printed.contains("fail Android targets"), "{printed}");
    assert!(events.borrow().is_empty(), "{:?}", events.borrow());
    assert!(streamed(&machine.fake).is_empty());
}

#[test]
fn only_y_runs_the_commands() {
    for (answer, runs) in [
        ("y", true),
        ("Y", true),
        ("y\r", true),
        ("n", false),
        ("", false),
        ("yes please", false),
        (" y", false),
    ] {
        let mut machine = Machine::healthy(Os::MacOs);
        machine.lack_second_target();
        machine.fake.input(answer);
        let run = fix_on(&machine.fake);
        let ran = streamed(&machine.fake);
        if runs {
            assert_eq!(ran.len(), 1, "{answer:?}: {}", run.printed);
            assert_eq!(words(&ran[0]), target_add(&ANDROID_TARGETS[1..]));
        } else {
            assert!(ran.is_empty(), "{answer:?}");
            assert!(run.printed.ends_with("no command was run\n"), "{answer:?}");
            assert_eq!(run.result.map_err(|f| f.outcome()), Err(Outcome::Setup));
        }
    }
}

#[test]
fn end_of_input_runs_nothing() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_second_target();
    let run = fix_on(&machine.fake);
    assert!(streamed(&machine.fake).is_empty());
    assert!(
        run.printed
            .ends_with(&format!("{PROMPT}\nno command was run\n")),
        "{}",
        run.printed
    );
    let failure = run.result.expect_err("the target is still missing");
    assert_eq!(failure.outcome(), Outcome::Setup);
}

#[test]
fn the_three_kinds_run_in_order() {
    let mut machine = Machine::healthy(Os::Linux);
    machine.lack_toolchain();
    machine.lack_cargo_ndk();
    machine.lack_ndk();
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    let listing = format!(
        "framebind doctor --fix runs these commands, in order:\n  rustup toolchain install \
         {RUST_VERSION}\n  rustup target add --toolchain {RUST_VERSION} {}\n  cargo install \
         cargo-ndk --version {CARGO_NDK_VERSION} --locked\n  sdkmanager \"{}\"\n{FROM_ANDROID_HOME}\
         {PROMPT}",
        LINUX_TARGETS.join(" "),
        ndk_package(),
    );
    assert!(run.printed.contains(&listing), "{}", run.printed);
    let ran = streamed(&machine.fake);
    let programs: Vec<&Path> = ran.iter().map(Invocation::program).collect();
    let rustup = machine.rustup();
    let sdkmanager = machine.sdkmanager();
    let cargo = machine.cargo();
    assert_eq!(programs, [&rustup, &rustup, &cargo, &sdkmanager]);
    assert_eq!(words(&ran[0]), ["toolchain", "install", RUST_VERSION]);
    assert_eq!(words(&ran[1]), target_add(&LINUX_TARGETS));
    assert_eq!(words(&ran[2]), cargo_ndk_install());
    assert_eq!(words(&ran[3]), [ndk_package()]);
}

/// A Mac that lacks the second Android target and, of the Apple targets, the two for iOS; the
/// one `rustup target add` of all three succeeds, and the checks run again find everything.
fn lack_android_and_apple_targets(machine: &mut Machine) {
    let rustup = machine.rustup();
    let listed = format!("{}\naarch64-apple-darwin\n", ANDROID_TARGETS[0]);
    machine.answer(&rustup, &target_list(), 0, &listed, "");
    let missing = [
        "x86_64-linux-android",
        "aarch64-apple-ios",
        "aarch64-apple-ios-sim",
    ];
    machine.then_answer(&rustup, &target_add(&missing), ok());
    machine.both_targets_after_fixes();
}

#[test]
fn the_kinds_run_in_order_on_a_mac_with_apple_targets_missing() {
    let mut machine = Machine::healthy(Os::MacOs);
    lack_android_and_apple_targets(&mut machine);
    machine.lack_cargo_ndk();
    machine.lack_ndk();
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    let listing = format!(
        "framebind doctor --fix runs these commands, in order:\n  rustup target add --toolchain \
         {RUST_VERSION} x86_64-linux-android aarch64-apple-ios aarch64-apple-ios-sim\n  cargo \
         install cargo-ndk --version {CARGO_NDK_VERSION} --locked\n  sdkmanager \"{}\"\n\
         {FROM_ANDROID_HOME}{PROMPT}",
        ndk_package(),
    );
    assert!(run.printed.contains(&listing), "{}", run.printed);
    let ran = streamed(&machine.fake);
    let programs: Vec<&Path> = ran.iter().map(Invocation::program).collect();
    let (rustup, cargo, sdkmanager) = (machine.rustup(), machine.cargo(), machine.sdkmanager());
    assert_eq!(programs, [&rustup, &cargo, &sdkmanager]);
    assert_eq!(
        words(&ran[0]),
        target_add(&[
            "x86_64-linux-android",
            "aarch64-apple-ios",
            "aarch64-apple-ios-sim"
        ])
    );
}

#[test]
fn an_apple_target_alone_still_runs_before_cargo_ndk() {
    let mut machine = Machine::healthy(Os::MacOs);
    let rustup = machine.rustup();
    let listed = format!("{}\naarch64-apple-darwin\n", ANDROID_TARGETS.join("\n"));
    machine.answer(&rustup, &target_list(), 0, &listed, "");
    machine.then_answer(
        &rustup,
        &target_add(&["aarch64-apple-ios", "aarch64-apple-ios-sim"]),
        ok(),
    );
    machine.both_targets_after_fixes();
    machine.lack_cargo_ndk();
    machine.fake.input("y");
    fix_on(&machine.fake);
    let ran = streamed(&machine.fake);
    let programs: Vec<&Path> = ran.iter().map(Invocation::program).collect();
    assert_eq!(programs, [&machine.rustup(), &machine.cargo()]);
}

#[test]
fn a_failed_sdkmanager_does_not_skip_the_targets() {
    let mut machine = Machine::healthy(Os::MacOs);
    lack_android_and_apple_targets(&mut machine);
    machine.lack_ndk();
    let sdkmanager = machine.sdkmanager();
    machine.answer(&sdkmanager, &[&ndk_package()], 1, "", "");
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    assert_eq!(
        run.result.expect_err("sdkmanager failed").outcome(),
        Outcome::StepFailed
    );
    let ran = streamed(&machine.fake);
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert_eq!(words(&ran[0])[..2], ["target", "add"]);
}

#[test]
fn rust_commands_never_download_a_toolchain() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_toolchain();
    machine.lack_cargo_ndk();
    machine.fake.input("y");
    fix_on(&machine.fake);
    let ran = streamed(&machine.fake);
    assert_eq!(ran.len(), 3);
    for invocation in &ran {
        let set = invocation.variables_set();
        assert!(
            set.iter()
                .any(|(name, value)| name == "RUSTUP_AUTO_INSTALL" && value == "0"),
            "{invocation:?}"
        );
    }
}

#[test]
fn fix_commands_get_no_standard_input() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_toolchain();
    machine.lack_cargo_ndk();
    machine.lack_ndk();
    machine.fake.input("y");
    fix_on(&machine.fake);
    let ran = streamed(&machine.fake);
    assert_eq!(ran.len(), 4);
    for invocation in &ran {
        assert!(!invocation.reads_input(), "{invocation:?}");
    }
}

#[test]
fn cargo_ndk_installs_on_the_pinned_toolchain() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_cargo_ndk();
    machine.fake.input("y");
    fix_on(&machine.fake);
    let ran = streamed(&machine.fake);
    assert_eq!(ran.len(), 1);
    assert_eq!(words(&ran[0]), cargo_ndk_install());
    assert!(
        ran[0]
            .variables_set()
            .iter()
            .any(|(name, value)| name == "RUSTUP_TOOLCHAIN" && value == RUST_VERSION),
        "{:?}",
        ran[0]
    );
}

#[test]
fn an_unsafe_package_name_is_refused_on_windows() {
    let fake = FakeSystem::new(Os::Windows);
    let sdkmanager = Path::new(r"C:\Sdk\cmdline-tools\latest\bin\sdkmanager.bat");
    assert!(package_install(&fake, sdkmanager, &[ndk_package()]).is_ok());
    for name in [
        "ndk&calc", "a|b", "100%", "x\"y", "a^b", "a<b", "a>b", "a!b",
    ] {
        let refused = package_install(&fake, sdkmanager, &[name.to_owned()])
            .expect_err("the name is refused");
        assert_eq!(refused.outcome(), Outcome::Setup, "{name}");
    }
    // A Unix `sdkmanager` is no batch file.
    let unix = package_install(
        &FakeSystem::new(Os::Linux),
        Path::new("/sdk/cmdline-tools/latest/bin/sdkmanager"),
        &["a&b".to_owned()],
    );
    assert!(unix.is_ok());
}

#[test]
fn a_read_error_runs_nothing() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_second_target();
    machine.fake.input("y");
    let events = RefCell::new(Vec::new());
    let mut watched = Watched::new(&machine.fake, &events);
    watched.read_fails = true;
    let mut printed = String::new();
    let result = doctor(&FIX, false, &watched, &mut |text| {
        printed.push_str(text);
        Ok(())
    });
    assert_eq!(*events.borrow(), ["read"]);
    assert!(
        printed.ends_with(&format!("{PROMPT}\nno command was run\n")),
        "{printed}"
    );
    assert_eq!(result.map_err(|f| f.outcome()), Err(Outcome::Setup));
}

#[test]
fn a_command_that_cannot_start_stops_the_rest() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_toolchain();
    machine.fake.input("y");
    let events = RefCell::new(Vec::new());
    let mut watched = Watched::new(&machine.fake, &events);
    watched.start_fails = true;
    let result = doctor(&FIX, false, &watched, &mut |_| Ok(()));
    // Two commands are listed; the first cannot start, so the second is never started.
    assert_eq!(*events.borrow(), ["read", "ran"]);
    let failure = result.expect_err("the start failed");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(
        failure.message(),
        Some(
            format!(
                "rustup toolchain install {RUST_VERSION} cannot be run; the commands after it \
                 did not run"
            )
            .as_str()
        )
    );
    let lists = machine
        .fake
        .invocations()
        .iter()
        .filter(|invocation| words(invocation) == ["toolchain", "list"])
        .count();
    assert_eq!(lists, 1);
}

#[test]
fn a_failed_command_stops_the_rest() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_toolchain();
    machine.lack_cargo_ndk();
    let rustup = machine.rustup();
    let install = ["toolchain", "install", RUST_VERSION];
    machine.answer(&rustup, &install, 1, "", "error: no network\n");
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    let ran = streamed(&machine.fake);
    assert_eq!(ran.len(), 1, "{}", run.printed);
    let failure = run.result.expect_err("the install failed");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(
        failure.message(),
        Some(
            format!(
                "rustup toolchain install {RUST_VERSION} failed; its error is above, and the \
                 commands after it did not run"
            )
            .as_str()
        )
    );
    // The checks do not run again after a failure.
    let lists = machine
        .fake
        .invocations()
        .iter()
        .filter(|invocation| words(invocation) == ["toolchain", "list"])
        .count();
    assert_eq!(lists, 1);
}

#[test]
fn checks_run_again_after_the_fixes() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_second_target();
    machine.both_targets_after_fixes();
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    assert_eq!(run.result, Ok(()), "{}", run.printed);
    let again = run
        .printed
        .split_once("The checks, run again:\n")
        .map(|(_, after)| after)
        .unwrap_or_else(|| panic!("no second report in {}", run.printed));
    assert!(
        again.contains(&format!(
            "ok   Android targets: {}\n",
            ANDROID_TARGETS.join(" and ")
        )),
        "{again}"
    );
    let lists = machine
        .fake
        .invocations()
        .iter()
        .filter(|invocation| words(invocation) == target_list())
        .count();
    assert_eq!(lists, 2);
}

#[test]
fn licences_are_never_accepted() {
    for os in Os::ALL {
        let mut machine = Machine::healthy(os);
        machine.lack_ndk();
        machine.lack_licences();
        machine.fake.input("y");
        let run = fix_on(&machine.fake);
        // sdkmanager installs a package only under an accepted licence, so no package is
        // offered while the licence is missing: the developer reads and accepts it.
        assert!(
            run.printed.ends_with(&format!("{NOTHING}{LICENCES_FIRST}")),
            "{os:?}: {}",
            run.printed
        );
        assert!(
            run.printed.contains("     fix: sdkmanager --licenses\n"),
            "{os:?}"
        );
        assert!(streamed(&machine.fake).is_empty(), "{os:?}");
        let licences = machine
            .fake
            .invocations()
            .into_iter()
            .any(|invocation| words(&invocation).iter().any(|word| word.contains("licen")));
        assert!(!licences, "{os:?}");
    }
}

#[test]
fn no_command_line_tools_offers_no_sdkmanager() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_ndk();
    let sdkmanager = machine.sdkmanager();
    machine.fake.remove(&sdkmanager);
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    assert!(run.printed.ends_with(NOTHING), "{}", run.printed);
    // The row keeps its printed step.
    assert!(
        run.printed
            .contains(&format!("     fix: sdkmanager \"{}\"\n", ndk_package())),
        "{}",
        run.printed
    );
    assert!(streamed(&machine.fake).is_empty());
    assert_eq!(run.result.map_err(|f| f.outcome()), Err(Outcome::Setup));
}

#[test]
fn windows_runs_sdkmanager_bat() {
    let mut machine = Machine::healthy(Os::Windows);
    machine.lack_ndk();
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    assert!(
        run.printed.contains(&format!(
            "  sdkmanager.bat \"{}\"\n{FROM_ANDROID_HOME}{PROMPT}",
            ndk_package()
        )),
        "{}",
        run.printed
    );
    let ran = streamed(&machine.fake);
    assert_eq!(ran.len(), 1);
    // The fake joins with this Mac's separator; the name is what differs on Windows.
    assert_eq!(ran[0].program(), machine.sdkmanager());
    assert_eq!(
        ran[0].program().file_name(),
        Some(OsStr::new("sdkmanager.bat"))
    );
    assert_eq!(words(&ran[0]), [ndk_package()]);
}

#[test]
fn sdkmanager_gets_no_sdk_root() {
    for os in Os::ALL {
        let mut machine = Machine::healthy(os);
        machine.lack_ndk();
        machine.fake.input("y");
        fix_on(&machine.fake);
        let ran = streamed(&machine.fake);
        assert_eq!(ran.len(), 1, "{os:?}");
        // The arguments are the package names alone, and the SDK's path is in none of them:
        // the sdkmanager in the SDK installs into that SDK.
        assert_eq!(words(&ran[0]), [ndk_package()], "{os:?}");
        // Its own folder: a batch file starts a program of the folder it runs in first.
        assert_eq!(
            Some(ran[0].folder()),
            machine.sdkmanager().parent(),
            "{os:?}"
        );
    }
}

#[test]
fn package_names_are_batch_safe() {
    let mut machine = Machine::healthy(Os::Windows);
    for folder in ["platforms", "build-tools", "platform-tools", "ndk"] {
        let path = machine.sdk.join(folder);
        machine.fake.remove(&path);
    }
    let sdkmanager = machine.sdkmanager();
    let names = [
        "platforms;android-36".to_owned(),
        "build-tools;36.0.0".to_owned(),
        "platform-tools".to_owned(),
        ndk_package(),
    ];
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    machine.then_answer(&sdkmanager, &names, ok());
    machine.fake.input("y");
    fix_on(&machine.fake);
    let ran = streamed(&machine.fake);
    assert_eq!(ran.len(), 1);
    assert_eq!(words(&ran[0]), names);
    assert!(ran[0].arguments().iter().all(|word| is_batch_safe(word)));
}

#[test]
fn an_unsafe_sdk_path_is_refused_on_windows() {
    let mut machine = Machine::healthy(Os::Windows);
    let sdk = PathBuf::from(r"C:\Android & Tools\Sdk");
    let sdkmanager = sdk
        .join("cmdline-tools")
        .join("latest")
        .join("bin")
        .join("sdkmanager.bat");
    machine
        .fake
        .variable("ANDROID_HOME", r"C:\Android & Tools\Sdk")
        .file(&sdk.join("licenses").join("android-sdk-license"), b"\n")
        .executable(&sdkmanager);
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    let failure = run.result.expect_err("the path is refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert!(
        failure
            .message()
            .is_some_and(|message| message.starts_with("the path of the Android SDK holds")),
        "{failure:?}"
    );
    assert!(!run.printed.contains(PROMPT), "{}", run.printed);
    assert!(streamed(&machine.fake).is_empty());
}

#[test]
fn nothing_to_fix_prints_the_plain_report() {
    let mut machine = Machine::healthy(Os::MacOs);
    let report = machine.report(true).render();
    let run = fix_on(&machine.fake);
    assert_eq!(run.printed, format!("{report}{NOTHING}"));
    assert_eq!(run.result, Ok(()));
    // A JDK is never installed: its row keeps its printed step.
    let java = machine.tool(&machine.tools_bin.clone(), "java");
    machine.fake.remove(&java);
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    assert!(run.printed.ends_with(NOTHING), "{}", run.printed);
    assert!(streamed(&machine.fake).is_empty());
    assert_eq!(run.result.map_err(|f| f.outcome()), Err(Outcome::Setup));
}

#[test]
fn an_app_channel_never_reaches_rustup() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    machine.fake.file(
        &app.join("rust-toolchain.toml"),
        b"[toolchain]\nchannel = \"--force\"\n",
    );
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    assert!(run.printed.ends_with(NOTHING), "{}", run.printed);
    assert!(streamed(&machine.fake).is_empty());
}

#[test]
fn an_app_on_the_pin_gets_its_target() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.enter_app();
    machine.lack_second_target();
    machine.fake.input("y");
    fix_on(&machine.fake);
    let ran = streamed(&machine.fake);
    assert_eq!(ran.len(), 1);
    assert_eq!(words(&ran[0]), target_add(&ANDROID_TARGETS[1..]));
    // Not in the app's folder, whose toolchain file and cargo settings would apply there.
    assert_eq!(ran[0].folder(), machine.cargo_bin);
}

#[test]
fn held_packages_are_named_beside_the_listing() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_toolchain();
    machine.lack_ndk();
    machine.lack_licences();
    machine.fake.input("n");
    let run = fix_on(&machine.fake);
    assert!(
        run.printed.contains(&format!(
            "  rustup target add --toolchain {RUST_VERSION} {}\n{LICENCES_FIRST}{PROMPT}",
            MAC_TARGETS.join(" ")
        )),
        "{}",
        run.printed
    );
    // No line about the licences while they are accepted.
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_ndk();
    machine.fake.input("n");
    let run = fix_on(&machine.fake);
    assert!(!run.printed.contains(LICENCES_FIRST), "{}", run.printed);
}

#[test]
fn the_listing_names_where_sdkmanager_comes_from() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_ndk();
    machine.fake.input("n");
    let run = fix_on(&machine.fake);
    assert!(
        run.printed.contains(&format!(
            "  sdkmanager \"{}\"\n{FROM_ANDROID_HOME}{PROMPT}",
            ndk_package()
        )),
        "{}",
        run.printed
    );
    // Inside an app whose local.properties sets sdk.dir, that SDK is the one.
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    let sdk = machine
        .sdk
        .to_str()
        .expect("a test path is UTF-8")
        .to_owned();
    machine.fake.file(
        &app.join("android").join("local.properties"),
        format!("sdk.dir={sdk}\n").as_bytes(),
    );
    machine.lack_ndk();
    machine.fake.input("n");
    let run = fix_on(&machine.fake);
    assert!(
        run.printed.contains(&format!(
            "\nsdkmanager is the one in the SDK that sdk.dir in the app's local.properties \
             names\n{PROMPT}"
        )),
        "{}",
        run.printed
    );
    // No line about sdkmanager when it is not listed.
    let mut machine = Machine::healthy(Os::MacOs);
    machine.lack_second_target();
    machine.fake.input("n");
    let run = fix_on(&machine.fake);
    assert!(
        !run.printed.contains("sdkmanager is the one"),
        "{}",
        run.printed
    );
}

#[test]
fn windows_lists_the_exe_names() {
    let mut machine = Machine::healthy(Os::Windows);
    machine.lack_toolchain();
    machine.lack_cargo_ndk();
    machine.fake.input("n");
    let run = fix_on(&machine.fake);
    let listing = format!(
        "  rustup.exe toolchain install {RUST_VERSION}\n  rustup.exe target add --toolchain \
         {RUST_VERSION} {}\n  cargo.exe install cargo-ndk --version {CARGO_NDK_VERSION} --locked\n",
        ANDROID_TARGETS.join(" ")
    );
    assert!(run.printed.contains(&listing), "{}", run.printed);
}

#[test]
fn cargo_ndk_waits_for_a_missing_app_toolchain() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    machine.fake.file(
        &app.join("rust-toolchain.toml"),
        b"[toolchain]\nchannel = \"nightly\"\n",
    );
    machine.lack_cargo_ndk();
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    // cargo install would run on the app's missing toolchain and fail after the yes.
    assert!(run.printed.ends_with(NOTHING), "{}", run.printed);
    assert!(streamed(&machine.fake).is_empty());
}

#[test]
fn cargo_ndk_installs_on_an_installed_app_toolchain() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    machine.fake.file(
        &app.join("rust-toolchain.toml"),
        b"[toolchain]\nchannel = \"stable\"\n",
    );
    let rustup = machine.rustup();
    let both = format!("{}\n", ANDROID_TARGETS.join("\n"));
    let list = ["target", "list", "--installed", "--toolchain", "stable"];
    machine.answer(&rustup, &list, 0, &both, "");
    machine.lack_cargo_ndk();
    machine.fake.input("y");
    fix_on(&machine.fake);
    let ran = streamed(&machine.fake);
    assert_eq!(ran.len(), 1);
    assert_eq!(words(&ran[0]), cargo_ndk_install());
    // The toolchain the row checked, by name: the command does not run where the app's file is read.
    assert!(
        ran[0]
            .variables_set()
            .contains(&("RUSTUP_TOOLCHAIN".to_owned(), "stable".into())),
        "{:?}",
        ran[0]
    );
    assert_eq!(ran[0].folder(), machine.cargo_bin);
}

#[test]
fn cargo_outside_cargo_home_gets_no_install() {
    let mut machine = Machine::healthy(Os::Linux);
    let home_cargo = machine.cargo();
    machine.fake.remove(&home_cargo);
    let other = machine.tool(&machine.tools_bin.clone(), "cargo");
    machine.fake.executable(&other);
    machine.fake.input("y");
    let run = fix_on(&machine.fake);
    // cargo install writes to ~/.cargo/bin, not beside this cargo, so the row would fail again.
    assert!(
        run.printed
            .contains("fail cargo-ndk: not in cargo's folder\n"),
        "{}",
        run.printed
    );
    assert!(run.printed.ends_with(NOTHING), "{}", run.printed);
    assert!(streamed(&machine.fake).is_empty());
}
