use std::path::Path;

use super::super::linux::TARGETS;
use super::super::route::{Purpose, Request};
use super::{
    CARGO, LOADER, Machine, RUSTC, SETTINGS, TAR, TRIPLE, cargo_build, good_program, installed_at,
    options,
};
use crate::arguments::{BuildOptions, Profile};
use crate::binary::tests::elf::{linux_program, versioned_program};
use crate::exit::Outcome;
use crate::pins::{FRAMEWORK_VERSION, LINUX_TARGETS};
use crate::system::fake::{RunMode, in_unix_form};
use crate::system::{Captured, Os, SharedMode, System};

const DEBUG: &str = "target/desktop/linux/debug";
const OUT: &str = "target/desktop/linux";
const RELEASE: &str = "target/desktop/linux/release";
const ARCHIVE_NAME: &str = "hello-0.2.0-linux-x86_64";
const C: &str = "libc.so.6";

fn tar_arguments() -> [String; 9] {
    [
        "--create".to_owned(),
        "--gzip".to_owned(),
        format!("--file={ARCHIVE_NAME}.tar.gz"),
        "--sort=name".to_owned(),
        "--owner=0".to_owned(),
        "--group=0".to_owned(),
        "--numeric-owner".to_owned(),
        format!("--transform=s,^release,{ARCHIVE_NAME},"),
        "release".to_owned(),
    ]
}

fn with_tar(mut machine: Machine, code: i32) -> Machine {
    let arguments = tar_arguments();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let archive = Path::new(&machine.folder)
        .join("target/desktop/linux/.release.1-0.framebind-tmp")
        .join(format!("{ARCHIVE_NAME}.tar.gz"));
    machine
        .fake
        .answer(TAR, &arguments, Captured::exited(code, "", ""))
        .effect(TAR, &arguments, &archive, b"packed");
    machine
}

fn failure_of(bytes: &[u8]) -> String {
    let mut machine = Machine::new();
    machine.makes(bytes);
    let failure = machine.refuses(&options(Profile::Debug));
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert!(machine.files_in(OUT).is_empty(), "nothing is left to ship");
    failure.to_string()
}

#[test]
fn linux_builds_on_linux_only() {
    for os in [Os::MacOs, Os::Windows] {
        let machine = Machine::at(os, "/work/hello");
        let failure = machine.refuses(&options(Profile::Debug));
        assert_eq!(failure.outcome(), Outcome::Setup);
        assert_eq!(
            failure.to_string(),
            "Linux apps build on a Linux machine; the guide's desktop section says why"
        );
        assert!(machine.ran().is_empty());
    }
}

#[test]
fn what_is_missing_is_refused_before_any_tool() {
    type Change = fn(&mut Machine);
    let cases: [(Change, &str); 6] = [
        (
            |machine| {
                machine
                    .fake
                    .remove(Path::new("/work/hello/framebind-desktop.properties"));
            },
            "no framebind-desktop.properties in this folder or above",
        ),
        (
            |machine| {
                machine
                    .fake
                    .remove(Path::new("/work/hello/framebind-desktop.properties"))
                    .file(Path::new("/work/hello/framebind-app.properties"), b"");
            },
            "framebind-desktop.properties is not in this app's folder",
        ),
        (
            |machine| machine.settings(&SETTINGS.replace("linux,windows", "windows")),
            "desktop.platforms in framebind-desktop.properties has no linux",
        ),
        (
            |machine| machine.settings(&SETTINGS.replace("Hello App", "a<b")),
            "desktop.title in framebind-desktop.properties is not a window title",
        ),
        (
            |machine| {
                machine.fake.remove(Path::new("/work/hello/Cargo.toml"));
            },
            "no Cargo.toml in the folder of framebind-desktop.properties or above",
        ),
        (
            |machine| {
                machine.fake.remove(Path::new(CARGO));
            },
            "cargo is not on PATH",
        ),
    ];
    for (change, sentence) in cases {
        let mut machine = Machine::new();
        change(&mut machine);
        let failure = machine.refuses(&options(Profile::Debug));
        assert_eq!(failure.outcome(), Outcome::Setup, "{sentence}");
        assert!(failure.to_string().contains(sentence), "{failure}");
        assert!(machine.ran().is_empty(), "{sentence}");
    }
}

#[test]
fn a_release_needs_tar_before_any_tool() {
    let mut machine = Machine::new();
    machine.fake.remove(Path::new(TAR));
    let failure = machine.refuses(&options(Profile::Release));
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert!(machine.ran().is_empty());
    machine.builds(&options(Profile::Debug));
}

#[test]
fn a_musl_host_is_refused() {
    for (code, printed) in [
        (0, "host: x86_64-unknown-linux-musl\n"),
        (0, "host: riscv64gc-unknown-linux-gnu\n"),
        (0, "rustc 1.101.0\n"),
        (1, "host: x86_64-unknown-linux-gnu\n"),
    ] {
        let mut machine = Machine::new();
        machine
            .fake
            .replace_answer(RUSTC, &["-vV"], Captured::exited(code, printed, ""));
        let failure = machine.refuses(&options(Profile::Debug));
        assert_eq!(failure.outcome(), Outcome::Setup, "{printed}");
        assert_eq!(machine.ran(), ["/cargo/bin/rustc -vV"], "{printed}");
    }
}

#[test]
fn the_targets_are_the_pinned_ones() {
    assert_eq!(TARGETS.map(|target| target.triple), LINUX_TARGETS);
}

#[test]
fn a_debug_build_makes_these_calls() {
    let machine = Machine::new();
    let console = machine.builds(&options(Profile::Debug));
    assert_eq!(
        machine.ran(),
        [
            "/cargo/bin/rustc -vV".to_owned(),
            format!("/cargo/bin/cargo fetch --locked --target {TRIPLE}"),
            "/cargo/bin/cargo pkgid --locked --offline framebind-desktop".to_owned(),
            format!(
                "/cargo/bin/cargo build --locked -p hello-desktop --target {TRIPLE} \
                 --message-format=json-render-diagnostics"
            ),
        ]
    );
    let size = good_program().len();
    assert_eq!(
        console.out(),
        format!(
            "ok cargo\nok program\nok share\nsize: {size} bytes\nAPP: /work/hello/{DEBUG}/hello\n"
        )
    );
    assert_eq!(console.err(), "");
}

#[test]
fn a_missing_lock_is_made_first() {
    let mut machine = Machine::new();
    machine.fake.remove(Path::new("/work/hello/Cargo.lock"));
    located(&mut machine, "/work/hello");
    machine.builds(&options(Profile::Debug));
    assert_eq!(machine.ran()[1..3], [LOCATE, GENERATE]);
}

const LOCATE: &str = "/cargo/bin/cargo locate-project --workspace --message-format plain";
const GENERATE: &str = "/cargo/bin/cargo generate-lockfile";

/// Cargo names the manifest in `root` as the workspace's.
fn located(machine: &mut Machine, root: &str) {
    machine.fake.answer(
        CARGO,
        &["locate-project", "--workspace", "--message-format", "plain"],
        Captured::exited(0, &format!("{root}/Cargo.toml\n"), ""),
    );
}

/// The app's folder holds no `Cargo.toml`: its crates are members of a workspace above.
#[test]
fn an_app_inside_another_workspace_builds_with_that_ones_lock() {
    let mut machine = Machine::new();
    machine
        .fake
        .remove(Path::new("/work/hello/Cargo.toml"))
        .remove(Path::new("/work/hello/Cargo.lock"))
        .file(
            Path::new("/work/Cargo.toml"),
            b"[workspace]\nmembers = [\"hello/crates/*\"]\n",
        )
        .file(Path::new("/work/Cargo.lock"), b"version = 4\n");
    located(&mut machine, "/work");
    let console = machine.builds(&options(Profile::Debug));
    let fetch = format!("/cargo/bin/cargo fetch --locked --target {TRIPLE}");
    assert_eq!(
        machine.ran()[1..3],
        [LOCATE, fetch.as_str()],
        "the lock above is there, so none is made"
    );
    assert!(
        console
            .out()
            .ends_with(&format!("APP: /work/hello/{DEBUG}/hello\n")),
        "the output stays in the app's folder"
    );
    machine.fake.remove(Path::new("/work/Cargo.lock"));
    machine.builds(&options(Profile::Debug));
    assert!(machine.ran().contains(&GENERATE.to_owned()));
}

/// The workspace above leaves the app out (`exclude`), and the app names none itself.
fn excluded_app() -> Machine {
    let mut machine = Machine::new();
    machine
        .fake
        .file(Path::new("/work/hello/Cargo.toml"), b"[package]\n")
        .file(
            Path::new("/work/Cargo.toml"),
            b"[workspace]\nexclude = [\"hello\"]\n",
        );
    machine
}

/// A new lock would move the versions that the app has locked.
#[test]
fn an_excluded_app_keeps_its_own_lock() {
    let machine = excluded_app();
    machine.builds(&options(Profile::Debug));
    assert!(!machine.ran().contains(&GENERATE.to_owned()));
}

/// A lock above the app's own workspace is another project's.
#[test]
fn an_excluded_app_takes_no_lock_from_above() {
    let mut machine = excluded_app();
    machine
        .fake
        .remove(Path::new("/work/hello/Cargo.lock"))
        .file(Path::new("/work/Cargo.lock"), b"version = 4\n");
    located(&mut machine, "/work/hello");
    machine.builds(&options(Profile::Debug));
    assert_eq!(machine.ran()[1..3], [LOCATE, GENERATE]);
}

#[test]
fn a_workspace_that_cargo_does_not_find_stops_the_build() {
    let mut machine = Machine::new();
    machine
        .fake
        .remove(Path::new("/work/hello/Cargo.lock"))
        .answer(
            CARGO,
            &["locate-project", "--workspace", "--message-format", "plain"],
            Captured::exited(101, "", ""),
        );
    let failure = machine.refuses(&options(Profile::Debug));
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(machine.ran().last().map(String::as_str), Some(LOCATE));
}

#[test]
fn the_identity_reaches_cargo_as_variables() {
    let machine = Machine::new();
    machine.builds(&options(Profile::Debug));
    let cargo = machine.fake.invocations().pop().expect("cargo ran");
    let set: Vec<(&str, &str)> = cargo
        .variables_set()
        .iter()
        .map(|(name, value)| (name.as_str(), value.to_str().expect("UTF-8")))
        .collect();
    assert_eq!(
        set,
        [
            ("PATH", "/cargo/bin:/usr/bin:/cargo/bin"),
            ("RUSTUP_AUTO_INSTALL", "0"),
            ("FRAMEBIND_DESKTOP_TITLE", "Hello App"),
            ("FRAMEBIND_DESKTOP_APP_ID", "com.example.hello_app"),
        ]
    );
    assert_eq!(
        cargo.variables_removed(),
        [
            "RUSTFLAGS",
            "CARGO_ENCODED_RUSTFLAGS",
            "CARGO_BUILD_RUSTFLAGS",
            "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS",
        ]
    );
}

#[test]
fn a_version_mismatch_stops_before_cargo() {
    let mut machine = Machine::new();
    let pkgid = ["pkgid", "--locked", "--offline", "framebind-desktop"];
    let other = Captured::exited(0, "registry+x#framebind-desktop@9.9.9\n", "");
    machine.fake.replace_answer(CARGO, &pkgid, other);
    let failure = machine.refuses(&options(Profile::Debug));
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.to_string(),
        format!(
            "this app uses Framebind 9.9.9; this tool is {FRAMEWORK_VERSION}: install the matching \
             tool with cargo install framebind-cli --version 9.9.9 --locked"
        )
    );
    assert_eq!(machine.ran().len(), 3);
}

#[test]
fn a_failed_cargo_step_ends_the_build() {
    for (arguments, sentence) in [
        (
            vec!["fetch", "--locked", "--target", TRIPLE],
            "cargo fetch --locked --target x86_64-unknown-linux-gnu failed in the app's folder",
        ),
        (
            vec!["pkgid", "--locked", "--offline", "framebind-desktop"],
            "cargo pkgid framebind-desktop failed in the app's folder",
        ),
        (
            cargo_build(Profile::Debug),
            "cargo build of the desktop crate failed",
        ),
    ] {
        let mut machine = Machine::new();
        let failed = Captured::exited(101, "", "");
        machine.fake.replace_answer(CARGO, &arguments, failed);
        let failure = machine.refuses(&options(Profile::Debug));
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        assert!(failure.to_string().starts_with(sentence), "{failure}");
        assert!(!machine.has_folder(OUT), "not even an empty folder");
    }
}

#[test]
fn a_failed_build_leaves_the_last_folder_and_no_archive() {
    let mut machine = with_tar(Machine::new(), 0);
    machine.builds(&options(Profile::Release));
    let archive = format!("{ARCHIVE_NAME}.tar.gz");
    let before = machine.files_in(OUT);
    assert!(before.contains(&archive), "{before:?}");
    let other = linux_program(&[C, "libssl.so.3"], &[], Some(LOADER));
    machine.makes(&other);
    machine.refuses(&options(Profile::Release));
    let kept: Vec<String> = before.into_iter().filter(|file| *file != archive).collect();
    assert_eq!(machine.files_in(OUT), kept);
    assert_eq!(kept.len(), 3);
}

#[test]
fn another_runs_work_is_left_alone() {
    let mut machine = Machine::new();
    let other = "/work/hello/target/desktop/linux/.debug.7-0.framebind-tmp/debug/hello";
    machine.fake.file(Path::new(other), b"theirs");
    machine.builds(&options(Profile::Debug));
    let files = machine.files_in(OUT);
    assert_eq!(files.len(), 4, "{files:?}");
    assert!(files.contains(&".debug.7-0.framebind-tmp/debug/hello".to_owned()));
}

/// Two other builds put their folder there in between.
#[test]
fn a_folder_put_there_in_between_is_replaced() {
    let mut machine = Machine::new();
    machine.builds(&options(Profile::Debug));
    let place = Path::new("/work/hello").join(DEBUG);
    let theirs = place.join("theirs");
    machine.fake.rival(&place, &theirs).rival(&place, &theirs);
    machine.builds(&options(Profile::Debug));
    let files = machine.files_in(OUT);
    assert_eq!(files.len(), 3, "{files:?}");
    assert!(!files.iter().any(|file| file.contains("theirs")));
}

#[test]
fn a_reader_that_stops_reading_stops_no_build() {
    let machine = with_tar(Machine::new(), 0);
    let console = super::Recorder {
        is_closed: true,
        ..super::Recorder::default()
    };
    let request = Request {
        options: &options(Profile::Release),
        purpose: Purpose::Ship,
        verbose: false,
        system: &machine.fake,
        console: &console,
    };
    assert!(super::route::build(&request).is_ok());
    assert_eq!(machine.files_in(OUT).len(), 4, "folder and archive");
}

#[test]
fn a_crate_ships_one_program() {
    let line = cargo_build(Profile::Debug);
    let mut machine = Machine::new();
    let two = machine.report("hello", Profile::Debug) + &machine.report("other", Profile::Debug);
    for (report, sentence) in [
        (two, "the desktop crate has more than one program"),
        (String::new(), "cargo reported no program"),
    ] {
        let report = Captured::exited(0, &report, "");
        machine.fake.replace_answer(CARGO, &line, report);
        let failure = machine.refuses(&options(Profile::Debug));
        assert!(failure.to_string().starts_with(sentence), "{failure}");
    }
    let odd = machine.report("a,b", Profile::Debug);
    let odd = Captured::exited(0, &odd, "");
    machine.fake.replace_answer(CARGO, &line, odd);
    let failure = machine.refuses(&options(Profile::Debug));
    assert!(
        failure.to_string().starts_with("the program's name"),
        "{failure}"
    );
}

#[test]
fn an_unlisted_library_fails_the_build() {
    let program = linux_program(&[C, "libssl.so.3"], &[], Some(LOADER));
    assert!(failure_of(&program).starts_with("the program needs libssl.so.3, which"));
}

#[test]
fn a_missing_libc_fails_the_build() {
    let program = linux_program(&["libm.so.6"], &[], Some(LOADER));
    assert_eq!(
        failure_of(&program),
        "the program's list of libraries lacks libc.so.6"
    );
}

#[test]
fn a_runpath_fails_the_build() {
    for (tag, entry) in [
        (15, "an RPATH entry"),
        (29, "a RUNPATH entry"),
        (0x6FFF_FEFC, "an audit library"),
        (0x6FFF_FEFB, "an audit library"),
        (0x7FFF_FFFF, "a filter library"),
        (0x7FFF_FFFD, "a filter library"),
    ] {
        let program = linux_program(&[C], &[tag], Some(LOADER));
        let wanted = format!("the program names {entry}, which");
        let failure = failure_of(&program);
        assert!(failure.starts_with(&wanted), "{failure}");
    }
}

#[test]
fn another_loader_fails_the_build() {
    for loader in [
        None,
        Some("/tmp/loader.so"),
        Some("/lib/ld-linux-aarch64.so.1"),
    ] {
        let program = linux_program(&[C], &[], loader);
        let failure = failure_of(&program);
        let wanted = "the program does not start with the system's dynamic loader";
        assert!(failure.starts_with(wanted), "{failure}");
    }
}

#[test]
fn a_file_that_is_no_elf_fails_the_build() {
    assert_eq!(
        failure_of(&[b'#'; 100]),
        "the program cannot be checked: the file is not an ELF file"
    );
}

#[test]
fn the_folder_holds_the_binary_and_share() {
    let mut machine = Machine::new();
    let old = Path::new("/work/hello").join(DEBUG).join("old/file");
    machine.fake.file(&old, b"left over");
    machine.builds(&options(Profile::Debug));
    assert_eq!(
        machine.files_in(DEBUG),
        [
            "hello",
            "share/applications/com.example.hello_app.desktop",
            "share/icons/hicolor/scalable/apps/com.example.hello_app.svg",
        ]
    );
    let folder = Path::new("/work/hello").join(DEBUG);
    for (path, mode) in [
        ("", SharedMode::Runs),
        ("hello", SharedMode::Runs),
        ("share", SharedMode::Runs),
        ("share/applications", SharedMode::Runs),
        ("share/icons", SharedMode::Runs),
        ("share/icons/hicolor", SharedMode::Runs),
        ("share/icons/hicolor/scalable", SharedMode::Runs),
        ("share/icons/hicolor/scalable/apps", SharedMode::Runs),
        (
            "share/applications/com.example.hello_app.desktop",
            SharedMode::Reads,
        ),
        (
            "share/icons/hicolor/scalable/apps/com.example.hello_app.svg",
            SharedMode::Reads,
        ),
    ] {
        assert_eq!(machine.fake.mode(&folder.join(path)), Some(mode), "{path}");
    }
}

#[test]
fn the_entry_starts_the_program_where_it_is() {
    let mut machine = Machine::new();
    machine.settings(&format!("{SETTINGS}desktop.categories = Office\n"));
    machine.builds(&options(Profile::Debug));
    let file = format!("{DEBUG}/share/applications/com.example.hello_app.desktop");
    let entry = machine.text(&file);
    assert!(entry.contains(&format!("\nExec=/work/hello/{DEBUG}/hello\n")));
    assert!(entry.ends_with("\nCategories=Office;\n"));
    machine.builds(&installed_at(Profile::Debug, "/usr/bin/hello"));
    assert!(machine.text(&file).contains("\nExec=/usr/bin/hello\n"));
}

#[test]
fn a_path_with_an_equal_sign_or_a_percent_is_refused() {
    for folder in ["/work/a=b", "/work/100%", "/work/Caf\u{e9}"] {
        let machine = Machine::at(Os::Linux, folder);
        let failure = machine.refuses(&options(Profile::Debug));
        assert_eq!(failure.outcome(), Outcome::Setup, "{folder}");
        assert!(failure.to_string().contains("--exec <path>"), "{failure}");
        assert!(machine.ran().is_empty(), "{folder}");
        machine.builds(&installed_at(Profile::Debug, "/usr/bin/hello"));
        // A release writes no path into its entry.
        with_tar(machine, 0).builds(&options(Profile::Release));
    }
}

#[test]
fn a_release_entry_names_the_program_alone() {
    let file = format!("{RELEASE}/share/applications/com.example.hello_app.desktop");
    let machine = with_tar(Machine::new(), 0);
    for purpose in [Purpose::Ship, Purpose::Run] {
        let (outcome, console) = machine.build_for(&options(Profile::Release), purpose);
        assert!(outcome.is_ok());
        let entry = machine.text(&file);
        assert!(entry.contains("\nExec=hello\n"), "{entry}");
        assert!(!entry.contains("/work"), "{entry}");
        let printed = console.out();
        assert!(printed.contains("until hello is in a folder on PATH; --exec <path>"));
    }
    machine.builds(&installed_at(Profile::Release, "/opt/hello/hello"));
    assert!(machine.text(&file).contains("\nExec=/opt/hello/hello\n"));
}

#[test]
fn a_release_names_the_oldest_glibc() {
    let mut machine = with_tar(Machine::new(), 0);
    let needed = ["libc.so.6", "libgcc_s.so.1"];
    machine.makes(&versioned_program(
        &needed,
        &["GLIBC_2.9", "GLIBC_2.34"],
        Some(LOADER),
    ));
    let printed = machine.builds(&options(Profile::Release)).out();
    assert!(printed.contains("\nglibc: 2.34 or newer; the program does not start on"));
    assert!(
        !machine
            .builds(&options(Profile::Debug))
            .out()
            .contains("glibc")
    );
}

/// What the linker of nixpkgs writes.
#[test]
fn a_nix_program_runs_here_and_ships_nowhere() {
    const NIX_LOADER: &str = "/nix/store/0c7c-glibc-2.42/lib/ld-linux-x86-64.so.2";
    let mut machine = with_tar(Machine::new(), 0);
    machine.makes(&linux_program(&[C], &[29], Some(NIX_LOADER)));
    let (outcome, console) = machine.build_for(&options(Profile::Debug), Purpose::Run);
    assert!(outcome.is_ok());
    assert!(console.err().contains("runs on NixOS only"));
    for (profile, purpose) in [
        (Profile::Debug, Purpose::Ship),
        (Profile::Release, Purpose::Ship),
        (Profile::Release, Purpose::Run),
    ] {
        let (outcome, _) = machine.build_for(&options(profile), purpose);
        let failure = outcome.map(drop).expect_err("refused");
        assert!(
            failure.to_string().contains("runs on NixOS only"),
            "{failure}"
        );
    }
    for program in [
        linux_program(&[C, "libssl.so.3"], &[29], Some(NIX_LOADER)),
        linux_program(&[C], &[], Some("/nix/store/x/lib/other.so")),
        linux_program(&[C], &[], Some("/home/nix/store/ld-linux-x86-64.so.2")),
    ] {
        machine.makes(&program);
        let (outcome, _) = machine.build_for(&options(Profile::Debug), Purpose::Run);
        assert!(outcome.is_err());
    }
}

#[test]
fn set_compiler_flags_are_named_and_not_shown() {
    let mut machine = Machine::new();
    machine
        .fake
        .variable("RUSTFLAGS", "-C SECRET")
        .variable("CARGO_ENCODED_RUSTFLAGS", "")
        .variable("CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS", "SECRET");
    assert_eq!(
        machine.builds(&options(Profile::Debug)).err(),
        "note: this build does not use RUSTFLAGS, CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS of \
         the environment; flags for the app go into .cargo/config.toml\n"
    );
}

#[test]
fn a_missing_or_linked_icon_ends_the_build() {
    let icon = Path::new("/work/hello/crates/hello-desktop/icon.svg");
    let mut machine = Machine::new();
    machine.fake.link(icon, Path::new("/home/dev/secret"));
    let failure = machine.refuses(&options(Profile::Debug));
    assert!(failure.to_string().contains("a link is not followed"));
    assert!(machine.files_in(OUT).is_empty());
    machine.fake.unlink(icon).remove(icon);
    let failure = machine.refuses(&options(Profile::Debug));
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert!(failure.to_string().contains("no icon.svg"), "{failure}");
}

#[test]
fn a_release_writes_the_archive() {
    let mut machine = with_tar(Machine::new(), 0);
    machine.fake.variable("TAR_OPTIONS", "--verbose");
    let console = machine.builds(&options(Profile::Release));
    let tar = machine.fake.invocations().pop().expect("tar ran");
    assert_eq!(
        tar.command_line(),
        format!("/usr/bin/tar {}", tar_arguments().join(" "))
    );
    assert_eq!(
        in_unix_form(&tar.folder().to_string_lossy()),
        "/work/hello/target/desktop/linux/.release.1-0.framebind-tmp"
    );
    assert_eq!(tar.variables_removed(), ["TAR_OPTIONS"]);
    assert_eq!(
        tar.variables_set()[0].1,
        "/usr/bin:/usr/bin:/cargo/bin",
        "gzip comes from an absolute folder"
    );
    let printed = console.out();
    assert!(printed.contains(&format!(
        "\nAPP: /work/hello/{RELEASE}/hello\nThe desktop entry"
    )));
    assert!(printed.contains("--exec <path>"));
    assert!(printed.ends_with(&format!(
        "\nARCHIVE: /work/hello/target/desktop/linux/{ARCHIVE_NAME}.tar.gz\n"
    )));
    let console = machine.builds(&installed_at(Profile::Release, "/usr/bin/hello"));
    assert!(!console.out().contains("--exec"));
}

#[test]
fn a_failed_tar_leaves_no_archive() {
    let machine = with_tar(Machine::new(), 2);
    let failure = machine.refuses(&options(Profile::Release));
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert!(failure.to_string().starts_with("tar could not pack"));
    assert!(machine.files_in("target/desktop").is_empty());
}

#[test]
fn a_home_path_in_the_binary_warns() {
    for (path, warns) in [
        ("/home/dev/.cargo/registry/src/x.rs", true),
        ("/work/hello/crates/hello/src/lib.rs", true),
        ("/cargo/registry/src/x.rs", false),
    ] {
        let mut machine = with_tar(Machine::new(), 0);
        let mut program = good_program();
        program.extend_from_slice(path.as_bytes());
        machine.makes(&program);
        let console = machine.builds(&options(Profile::Release));
        let warning = console.err();
        assert_eq!(
            warning.starts_with("warning: the program holds a path"),
            warns
        );
        assert!(!warning.contains("/home/dev"), "{warning}");
        assert_eq!(machine.builds(&options(Profile::Debug)).err(), "");
    }
}

#[test]
fn allow_screenshots_changes_nothing_on_linux() {
    let machine = Machine::new();
    let plain = machine.builds(&options(Profile::Debug)).out();
    let allowed = BuildOptions {
        allow_screenshots: true,
        ..options(Profile::Debug)
    };
    assert_eq!(
        machine.builds(&allowed).out(),
        format!(
            "Linux has no screen-capture block, so --allow-screenshots changes nothing\n{plain}"
        )
    );
}

#[test]
fn no_line_prints_a_setting_or_a_variable() {
    let mut machine = with_tar(Machine::new(), 0);
    machine.settings(&SETTINGS.replace("Hello App", "SECRET Title"));
    machine.fake.variable("CARGO_HOME", "/SECRET/cargo");
    let console = machine.builds(&options(Profile::Release));
    let printed = console.out() + &console.err();
    assert!(!printed.contains("SECRET"), "{printed}");
    assert!(!printed.contains("com.example"), "{printed}");
}

#[test]
fn the_assets_ship_beside_the_program() {
    let mut machine = with_tar(Machine::new(), 0);
    let source = Path::new("/work/hello/assets");
    machine
        .fake
        .file(&source.join("images/beach.jpg"), b"a beach");
    let packed = "target/desktop/linux/.release.1-0.framebind-tmp/release/assets/images/beach.jpg";
    machine.fake.watch(&Path::new("/work/hello").join(packed));
    for (profile, purpose, out) in [
        (Profile::Debug, Purpose::Ship, DEBUG),
        (Profile::Debug, Purpose::Run, DEBUG),
        (Profile::Release, Purpose::Ship, RELEASE),
    ] {
        let (outcome, console) = machine.build_for(&options(profile), purpose);
        assert!(outcome.is_ok());
        assert!(console.out().contains("\nok share\nok assets\n"));
        let asset = format!("{out}/assets/images/beach.jpg");
        assert_eq!(machine.text(&asset), "a beach");
    }
    let at_tar = machine.fake.watched_at_runs().pop().expect("tar ran");
    assert!(at_tar[0].is_some(), "the archive has them");

    machine.fake.remove(source);
    let console = machine.builds(&options(Profile::Release));
    assert!(!console.out().contains("ok assets"));
    assert!(!machine.has_folder(&format!("{RELEASE}/assets")));
}

#[test]
fn a_refused_asset_stops_before_any_tool() {
    let mut machine = Machine::new();
    let assets = Path::new("/work/hello/assets");
    machine
        .fake
        .file(&assets.join("a.png"), b"")
        .file(&assets.join("A.png"), b"");
    let failure = machine.refuses(&options(Profile::Debug));
    assert_eq!(failure.outcome(), Outcome::Setup);
    let named = "assets/A.png and assets/a.png differ only in case";
    assert!(failure.to_string().starts_with(named), "{failure}");
    assert!(machine.ran().is_empty());
}

fn with_notifications(mut machine: Machine) -> Machine {
    for profile in [Profile::Debug, Profile::Release] {
        let library = machine
            .report("framebind_plugin_notifications_desktop", profile)
            .replace("\"bin\"", "\"lib\"");
        let report = library + &machine.report("hello", profile);
        machine.fake.replace_answer(
            CARGO,
            &cargo_build(profile),
            Captured::exited(0, &report, ""),
        );
    }
    machine
}

const SERVICE: &str = "share/dbus-1/services/com.example.hello_app.service";
const NO_SERVICE: &str = "The D-Bus service file for taps on notifications is not written";

#[test]
fn an_app_with_notifications_gets_the_service_file() {
    let machine = with_notifications(with_tar(Machine::new(), 0));
    let service =
        |exec: &str| format!("[D-BUS Service]\nName=com.example.hello_app\nExec={exec}\n");
    let console = machine.builds(&options(Profile::Debug));
    assert!(!console.out().contains(NO_SERVICE));
    let debug = format!("{DEBUG}/{SERVICE}");
    let built = format!("/work/hello/{DEBUG}/hello");
    assert_eq!(machine.text(&debug), service(&built));
    let entry = format!("{DEBUG}/share/applications/com.example.hello_app.desktop");
    assert!(!machine.text(&entry).contains("DBusActivatable"));
    let folder = Path::new("/work/hello").join(DEBUG);
    for (path, mode) in [
        ("share/dbus-1", SharedMode::Runs),
        ("share/dbus-1/services", SharedMode::Runs),
        (SERVICE, SharedMode::Reads),
    ] {
        assert_eq!(machine.fake.mode(&folder.join(path)), Some(mode), "{path}");
    }
    machine.builds(&installed_at(Profile::Release, "/usr/bin/hello"));
    let release = format!("{RELEASE}/{SERVICE}");
    assert_eq!(machine.text(&release), service("/usr/bin/hello"));
}

#[test]
fn a_service_file_that_starts_nothing_is_not_written() {
    let machine = with_notifications(with_tar(Machine::new(), 0));
    for given in [
        options(Profile::Release),
        installed_at(Profile::Release, "/opt/a$b/hello"),
    ] {
        let printed = machine.builds(&given).out();
        let lines = printed.lines().filter(|line| line.contains(NO_SERVICE));
        assert_eq!(lines.count(), 1, "{printed}");
        assert!(!machine.has_folder(&format!("{RELEASE}/share/dbus-1")));
    }
    let console = with_tar(Machine::new(), 0).builds(&options(Profile::Release));
    assert!(!console.out().contains(NO_SERVICE), "no plugin, no line");
}

const GPG: &str = "/usr/bin/gpg";
const WORK: &str = "/work/hello/target/desktop/linux/.release.1-0.framebind-tmp";
const KEY: &str = "SECRET Name <secret@example.com>";

fn signed() -> BuildOptions {
    BuildOptions {
        sign: Some(KEY.to_owned()),
        ..options(Profile::Release)
    }
}

const FINGERPRINT: &str = "0123456789ABCDEF0123456789ABCDEF01234567";
const OTHER_FINGERPRINT: &str = "89ABCDEF0123456789ABCDEF0123456789ABCDEF";
const LIST: [&str; 3] = ["--batch", "--with-colons", "--list-secret-keys"];

/// A key as `gpg --with-colons` lists it, with a subkey whose fingerprint is never the key's.
fn listed(validity: &str, capabilities: &str, fingerprint: &str) -> String {
    format!(
        "sec:{validity}:255:22:89ABCDEF01234567:1767000000:1798000000::u:::{capabilities}:::+::ed25519:::0:\n\
         fpr:::::::::{fingerprint}:\n\
         grp:::::::::1111111111111111111111111111111111111111:\n\
         uid:u::::1767000000::2222222222222222222222222222222222222222::{KEY}::::::::::0:\n\
         ssb:u:255:22:3333333333333333:1767000000::::::s:::+::ed25519::\n\
         fpr:::::::::4444444444444444444444444444444444444444:\n"
    )
}

/// With a `gpg` that answers `query` with this list of keys.
fn lists(machine: &mut Machine, query: &str, code: i32, output: &str) {
    let arguments = [LIST[0], LIST[1], LIST[2], query];
    machine.fake.executable(Path::new(GPG)).replace_answer(
        GPG,
        &arguments,
        Captured::exited(code, output, KEY),
    );
}

/// With a `gpg` that has one key and ends with these two codes.
fn with_gpg(mut machine: Machine, sign: i32, verify: i32) -> Machine {
    lists(&mut machine, KEY, 0, &listed("u", "scESC", FINGERPRINT));
    let archive = format!("{ARCHIVE_NAME}.tar.gz");
    let signature = format!("{archive}.asc");
    let arguments = [
        "--armor",
        "--detach-sign",
        "--local-user",
        FINGERPRINT,
        "--output",
        &signature,
        &archive,
    ];
    let says = |code| Captured::exited(code, KEY, KEY);
    machine
        .fake
        .executable(Path::new(GPG))
        .replace_answer(GPG, &arguments, says(sign))
        .effect(
            GPG,
            &arguments,
            &Path::new(WORK).join(&signature),
            b"signature",
        )
        .replace_answer(GPG, &["--verify", &signature, &archive], says(verify));
    machine
}

#[test]
fn a_signed_release_has_a_checked_signature_beside_the_archive() {
    let machine = with_gpg(with_tar(Machine::new(), 0), 0, 0);
    let console = machine.builds(&signed());
    let archive = format!("{ARCHIVE_NAME}.tar.gz");
    let runs = machine.fake.recorded();
    let [.., (_, tar), (sign_mode, sign), (verify_mode, verify)] = &runs[..] else {
        panic!("{runs:?}");
    };
    assert_eq!(tar.program(), Path::new(TAR));
    assert_eq!(
        sign.arguments(),
        [
            "--armor",
            "--detach-sign",
            "--local-user",
            FINGERPRINT,
            "--output",
            &format!("{archive}.asc"),
            &archive,
        ]
    );
    assert_eq!(
        verify.command_line(),
        format!("{GPG} --verify {archive}.asc {archive}")
    );
    for (mode, run) in [(sign_mode, sign), (verify_mode, verify)] {
        assert_eq!(*mode, RunMode::Streamed);
        assert_eq!(in_unix_form(&run.folder().to_string_lossy()), WORK);
        assert!(!run.shows_output(), "gpg names the key");
    }
    assert!(sign.reads_input(), "gpg can ask for a passphrase");
    let ran = machine.ran();
    let place_of = |program: &str| ran.iter().position(|run| run.starts_with(program));
    assert!(
        place_of(GPG) < place_of(CARGO),
        "the key is looked up first"
    );
    let (mode, list) = &runs[place_of(GPG).expect("gpg ran")];
    assert_eq!(*mode, RunMode::Captured);
    assert_eq!(list.arguments(), [LIST[0], LIST[1], LIST[2], KEY]);
    assert_eq!(machine.text(&format!("{OUT}/{archive}.asc")), "signature");
    let printed = console.out();
    assert!(
        printed.contains("ok archive\nok signature\nsize: "),
        "{printed}"
    );
    let place = format!("/work/hello/{OUT}/{archive}");
    assert!(
        printed.ends_with(&format!("\nARCHIVE: {place}\nSIGNATURE: {place}.asc\n")),
        "{printed}"
    );
    assert!(!(printed + &console.err()).contains("SECRET"));
}

#[test]
fn an_old_signature_never_stays_beside_a_new_archive() {
    let machine = with_gpg(with_tar(Machine::new(), 0), 0, 0);
    let signature = format!("{ARCHIVE_NAME}.tar.gz.asc");
    machine.builds(&signed());
    assert!(machine.files_in(OUT).contains(&signature));
    let runs = machine.ran().len();
    let console = machine.builds(&options(Profile::Release));
    assert!(!machine.files_in(OUT).contains(&signature));
    assert!(!console.out().contains("SIGNATURE"));
    assert!(!console.out().contains("signature"));
    assert!(!machine.ran()[runs..].iter().any(|run| run.starts_with(GPG)));

    // One of another hand goes too, before anything can fail.
    let mut machine = with_tar(Machine::new(), 2);
    let place = Path::new("/work/hello").join(OUT).join(&signature);
    machine.fake.file(&place, b"old");
    machine.refuses(&options(Profile::Release));
    assert!(!machine.fake.exists(&place));
}

#[test]
fn a_failed_signature_leaves_the_last_build() {
    let sentences = [
        (2, 0, "gpg could not sign the archive;"),
        (0, 1, "gpg --verify refused the new signature;"),
    ];
    for (sign, verify, sentence) in sentences {
        let mut machine = with_gpg(with_tar(Machine::new(), 0), 0, 0);
        machine.builds(&signed());
        let before = machine.files_in(OUT);
        assert_eq!(before.len(), 5, "{before:?}");
        for file in &before {
            let place = Path::new("/work/hello").join(OUT).join(file);
            machine.fake.file(&place, b"the last build");
        }
        let machine = with_gpg(machine, sign, verify);
        let failure = machine.refuses(&signed());
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        let shown = format!("{failure} {failure:?}");
        assert!(shown.starts_with(sentence), "{shown}");
        assert!(!shown.contains("SECRET"), "{shown}");
        assert_eq!(machine.files_in(OUT), before);
        for file in &before {
            assert_eq!(machine.text(&format!("{OUT}/{file}")), "the last build");
        }
    }
}

#[test]
fn a_program_that_fails_its_check_is_not_signed() {
    let mut machine = with_gpg(with_tar(Machine::new(), 0), 0, 0);
    machine.makes(&linux_program(&[C, "libssl.so.3"], &[], Some(LOADER)));
    machine.refuses(&signed());
    assert!(
        !machine
            .ran()
            .iter()
            .any(|run| run.contains("--detach-sign"))
    );
}

#[test]
fn a_signed_release_needs_gpg_before_any_tool() {
    let machine = with_tar(Machine::new(), 0);
    let failure = machine.refuses(&signed());
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert!(failure.to_string().starts_with("gpg is not on PATH"));
    assert!(machine.ran().is_empty());
}

/// The failure of a signed build that stops before cargo, or `None` when it signs.
fn refusal_of_key(name: &str, query: &str, code: i32, output: &str) -> Option<String> {
    let mut machine = with_gpg(with_tar(Machine::new(), 0), 0, 0);
    lists(&mut machine, query, code, output);
    let given = BuildOptions {
        sign: Some(name.to_owned()),
        ..options(Profile::Release)
    };
    let (Err(failure), _) = machine.build_for(&given, Purpose::Ship) else {
        assert!(
            machine
                .ran()
                .iter()
                .any(|run| run.contains("--detach-sign"))
        );
        return None;
    };
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert!(!machine.ran().iter().any(|run| run.starts_with(CARGO)));
    let shown = format!("{failure} {failure:?}");
    assert!(
        !shown.contains("SECRET") && !shown.contains(name),
        "{shown}"
    );
    Some(failure.to_string())
}

/// `gpg` matches a bare address as a part of one: `bob@` finds `notbob@` too.
#[test]
fn an_address_and_a_fingerprint_are_asked_for_exactly() {
    let long = "0123456789abcdef".repeat(4);
    for (name, query) in [
        ("bob@example.com", "<bob@example.com>"),
        ("Bob <bob@example.com>", "Bob <bob@example.com>"),
        ("Bob Example", "Bob Example"),
        ("a@b@example.com", "a@b@example.com"),
        (FINGERPRINT, FINGERPRINT),
        ("0x0123456789ABCDEF0123456789ABCDEF01234567", FINGERPRINT),
        (
            "0123 4567 89AB CDEF 0123  4567 89AB CDEF 0123 4567",
            FINGERPRINT,
        ),
        (&long, &long),
        (&FINGERPRINT[1..], &FINGERPRINT[1..]),
    ] {
        let key = listed("u", "scESC", FINGERPRINT);
        assert_eq!(refusal_of_key(name, query, 0, &key), None, "{name}");
    }
}

#[test]
fn only_one_usable_key_signs() {
    let good = listed("u", "scESC", FINGERPRINT);
    let also_good = listed("-", "SC", OTHER_FINGERPRINT);
    let useless = [
        listed("e", "sc", OTHER_FINGERPRINT),
        listed("r", "scSC", OTHER_FINGERPRINT),
        listed("d", "scSC", OTHER_FINGERPRINT),
        listed("i", "scSC", OTHER_FINGERPRINT),
        listed("u", "scSCD", OTHER_FINGERPRINT),
        listed("u", "cEC", OTHER_FINGERPRINT),
    ];
    let none = "no key of yours that can sign fits --sign;";
    let several = "more than one of your keys fits --sign; give the key's fingerprint";
    let refusal = |code, output: &str| refusal_of_key(KEY, KEY, code, output);
    for key in &useless {
        let refused = refusal(0, key).expect(key);
        assert!(refused.starts_with(none), "{refused}");
        assert_eq!(refusal(0, &format!("{key}{good}")), None, "{key}");
        assert_eq!(refusal(0, &format!("{good}{key}")), None, "{key}");
    }
    for code in [0, 2] {
        let refused = refusal(code, "").expect("no key");
        assert!(refused.starts_with(none), "{refused}");
    }
    let two = format!("{good}{also_good}");
    assert_eq!(refusal(0, &two).as_deref(), Some(several));
}

#[test]
fn an_unreadable_list_of_keys_stops_the_build() {
    let good = listed("u", "scESC", FINGERPRINT);
    let no_fingerprint = good.replace(&format!("fpr:::::::::{FINGERPRINT}:\n"), "");
    for (code, output) in [
        (2, good.as_str()),
        (0, "sec\n"),
        (0, "sec:u:255\n"),
        (0, &no_fingerprint),
        (0, &format!("{no_fingerprint}{good}")),
        (
            0,
            &format!("{}\n{good}", no_fingerprint.lines().next().expect("a line")),
        ),
        (0, no_fingerprint.lines().next().expect("a line")),
        (0, &listed("", "scESC", FINGERPRINT)),
        (0, &listed("?", "scESC", FINGERPRINT)),
        (0, &listed("uu", "scESC", FINGERPRINT)),
        (0, &listed("u", "scESC", &FINGERPRINT[1..])),
        (
            0,
            &listed("u", "scESC", "-123456789ABCDEF0123456789ABCDEF01234567"),
        ),
    ] {
        let refused = refusal_of_key(KEY, KEY, code, output).expect(output);
        assert!(
            refused.starts_with("gpg's list of your keys cannot be read"),
            "{output}: {refused}"
        );
    }
}

/// Another build of the same app may end while this one packs.
#[test]
fn a_signature_that_appears_during_the_build_goes_too() {
    let mut machine = with_tar(Machine::new(), 0);
    let signature = format!("{ARCHIVE_NAME}.tar.gz.asc");
    let place = Path::new("/work/hello").join(OUT).join(&signature);
    let arguments = tar_arguments();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    machine.fake.effect(TAR, &arguments, &place, b"of another");
    machine.builds(&options(Profile::Release));
    assert!(!machine.files_in(OUT).contains(&signature));
}
