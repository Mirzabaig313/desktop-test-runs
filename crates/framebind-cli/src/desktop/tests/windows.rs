//! The answers of the Windows tools are those of the tests of `tools::windows`. They were not
//! recorded on a Windows machine.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::super::route::{Built, MAX_BUSY_TRIES, Purpose, Request};
use super::super::{launch, windows};
use super::resources::{ico, png};
use super::{Recorder, SETTINGS};
use crate::arguments::{BuildOptions, Platform, Profile, RunOptions};
use crate::binary::pe::{LOAD_LIBRARY_SEARCH_SYSTEM32, SUBSYSTEM_CONSOLE, SUBSYSTEM_WINDOWS};
use crate::binary::tests::pe::{LOAD_CONFIG_BYTES, Options, exe};
use crate::create::icon::placeholder_ico;
use crate::exit::{Failure, Outcome};
use crate::pins::{FRAMEWORK_VERSION, WINDOWS_SYSTEM_DLLS};
use crate::system::fake::{FakeSystem, RunMode, in_unix_form};
use crate::system::{Captured, Invocation, MAX_CHECK_RUN_MS, Os, System};

const ROOT: &str = r"C:\work\hello";
const X64: &str = "x86_64-pc-windows-msvc";
const ARM64: &str = "aarch64-pc-windows-msvc";
const KITS: &str = r"C:\Kits\10\";
const VISUAL_STUDIO: &str = r"C:\VS\2022";
const ARCHIVE_NAME: &str = "hello-0.2.0-windows-x86_64";
const MESSAGES: &str = "--message-format=json-render-diagnostics";
const METADATA: [&str; 6] = [
    "metadata",
    "--no-deps",
    "--format-version",
    "1",
    "--locked",
    "--offline",
];
const TARGET_LIST: [&str; 5] = ["target", "list", "--installed", "--toolchain", "1.101.0"];
const BUILD_QUERY: [&str; 4] = [
    "query",
    r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
    "/v",
    "CurrentBuildNumber",
];

fn below(folder: impl AsRef<Path>, parts: &str) -> PathBuf {
    let folder = folder.as_ref().to_path_buf();
    parts.split('/').fold(folder, |path, part| path.join(part))
}

fn text_of(path: &Path) -> String {
    path.to_str().expect("UTF-8").to_owned()
}

fn cargo_tool(name: &str) -> String {
    text_of(&Path::new(r"C:\cargo\bin").join(name))
}

fn system32(name: &str) -> String {
    text_of(&below(r"C:\Windows", "System32").join(name))
}

fn vswhere() -> String {
    let folder = below(
        r"C:\Program Files (x86)",
        "Microsoft Visual Studio/Installer",
    );
    text_of(&folder.join("vswhere.exe"))
}

fn searches(component: &str) -> [Vec<String>; 3] {
    let common = "-products * -property installationPath -utf8";
    [
        format!("-latest -requires {component} {common}"),
        format!("-prerelease -latest -requires {component} {common}"),
        format!("-prerelease -all {common}"),
    ]
    .map(|line| line.split(' ').map(str::to_owned).collect())
}

fn words(list: &[String]) -> Vec<&str> {
    list.iter().map(String::as_str).collect()
}

fn good(profile: Profile) -> Options<'static> {
    Options {
        subsystem: match profile {
            Profile::Debug => SUBSYSTEM_CONSOLE,
            Profile::Release => SUBSYSTEM_WINDOWS,
        },
        dlls: &["KERNEL32.dll", "USER32.dll", "ntdll.dll"],
        pdb: Some(b"hello.pdb"),
        ..Options::default()
    }
}

struct Machine {
    fake: FakeSystem,
    triple: &'static str,
}

impl Machine {
    fn new() -> Self {
        Self::of(X64, X64)
    }

    fn of(host: &str, triple: &'static str) -> Self {
        let mut fake = FakeSystem::new(Os::Windows);
        fake.variable("PATH", r"relative;C:\cargo\bin")
            .variable("USERPROFILE", r"C:\Users\dev")
            .variable("SystemRoot", r"C:\Windows")
            .variable("ProgramFiles(x86)", r"C:\Program Files (x86)")
            .current_folder(ROOT)
            .folder(Path::new(VISUAL_STUDIO));
        for tool in [
            cargo_tool("cargo.exe"),
            cargo_tool("rustc.exe"),
            cargo_tool("rustup.exe"),
            system32("reg.exe"),
            system32("tar.exe"),
            vswhere(),
        ] {
            fake.executable(Path::new(&tool));
        }
        for (file, bytes) in [
            ("framebind-desktop.properties", SETTINGS.as_bytes()),
            ("Cargo.toml", b"[workspace]\n"),
            ("Cargo.lock", b"version = 4\n"),
            ("crates/hello-desktop/Cargo.toml", b"[package]\n"),
            ("crates/hello-desktop/icon.ico", &placeholder_ico()),
        ] {
            fake.file(&below(ROOT, file), bytes);
        }
        let mut machine = Self { fake, triple };
        machine.has_tools(if triple == X64 { "x64" } else { "arm64" });
        let host = format!("rustc 1.101.0\r\nhost: {host}\r\n");
        let pkgid = format!("registry+https://x#framebind-desktop@{FRAMEWORK_VERSION}\r\n");
        let metadata = machine.metadata(&["hello"]);
        machine.answers("rustc.exe", &["-vV"], &host);
        machine.answers("rustup.exe", &TARGET_LIST, &format!("{X64}\r\n{ARM64}\r\n"));
        machine.answers("cargo.exe", &["fetch", "--locked", "--target", triple], "");
        let pkgid_line = ["pkgid", "--locked", "--offline", "framebind-desktop"];
        machine.answers("cargo.exe", &pkgid_line, &pkgid);
        machine.answers("cargo.exe", &METADATA, &metadata);
        for profile in [Profile::Debug, Profile::Release] {
            let report = machine.report("hello.exe", profile);
            machine.answers("cargo.exe", &machine.cargo_build(profile), &report);
            let for_it = Options {
                machine: if triple == X64 { 0x8664 } else { 0xAA64 },
                ..good(profile)
            };
            machine.makes(profile, &for_it);
        }
        machine
    }

    fn has_tools(&mut self, processor: &str) {
        let reg = system32("reg.exe");
        let folder_query = |key: &'static str, name: &'static str| {
            (vec!["query", key, "/v", name, "/reg:32"], name, KITS)
        };
        for (query, name, value) in [
            (BUILD_QUERY.to_vec(), "CurrentBuildNumber", "26100"),
            folder_query(
                r"HKLM\SOFTWARE\Microsoft\Microsoft SDKs\Windows\v10.0",
                "InstallationFolder",
            ),
            folder_query(
                r"HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots",
                "KitsRoot10",
            ),
        ] {
            let line = format!("    {name}    REG_SZ    {value}\r\n");
            self.fake
                .answer(&reg, &query, Captured::exited(0, &line, ""));
        }
        let component = if processor == "x64" {
            "Microsoft.VisualStudio.Component.VC.Tools.x86.x64"
        } else {
            "Microsoft.VisualStudio.Component.VC.Tools.ARM64"
        };
        for (search, found) in searches(component).iter().zip([VISUAL_STUDIO, "", ""]) {
            let found = Captured::exited(0, &format!("{found}\r\n"), "");
            self.fake.answer(&vswhere(), &words(search), found);
        }
        let version = below(KITS, "Lib/10.0.26100.0");
        // rustc looks for the x64 library on every processor.
        self.fake
            .file(&below(&version, "um/x64/kernel32.lib"), b"")
            .file(
                &below(&version, &format!("um/{processor}/kernel32.lib")),
                b"",
            )
            .file(
                &below(&version, &format!("ucrt/{processor}/libucrt.lib")),
                b"",
            );
    }

    fn answers(&mut self, tool: &str, arguments: &[&str], printed: &str) {
        let answer = Captured::exited(0, printed, "");
        self.fake
            .replace_answer(&cargo_tool(tool), arguments, answer);
    }

    fn cargo_build(&self, profile: Profile) -> Vec<&'static str> {
        let mut line = vec!["build", "--locked", "-p", "hello-desktop"];
        line.extend(["--target", self.triple]);
        if profile == Profile::Release {
            line.push("--release");
        }
        line.push(MESSAGES);
        line
    }

    fn built(&self, name: &str, profile: Profile) -> PathBuf {
        let folder = match profile {
            Profile::Debug => "debug",
            Profile::Release => "release",
        };
        below(ROOT, &format!("target/{}/{folder}/{name}", self.triple))
    }

    fn report(&self, name: &str, profile: Profile) -> String {
        let built = json(&self.built(name, profile));
        let manifest = json(&below(ROOT, "crates/hello-desktop/Cargo.toml"));
        format!(
            "{{\"reason\":\"compiler-artifact\",\"package_id\":\"path+file:///C:/work/hello/crates/\
             hello-desktop#0.2.0\",\"manifest_path\":\"{manifest}\",\"target\":{{\"kind\":[\"bin\"],\
             \"crate_types\":[\"bin\"],\"name\":\"hello\"}},\"filenames\":[\"{built}\"],\
             \"executable\":\"{built}\",\"fresh\":false}}\r\n"
        )
    }

    fn metadata(&self, programs: &[&str]) -> String {
        let targets: Vec<String> = programs
            .iter()
            .map(|name| {
                format!("{{\"kind\":[\"bin\"],\"crate_types\":[\"bin\"],\"name\":\"{name}\"}}")
            })
            .collect();
        let manifest = json(&below(ROOT, "crates/hello-desktop/Cargo.toml"));
        format!(
            "{{\"packages\":[{{\"name\":\"hello-desktop\",\"version\":\"0.2.0\",\"dependencies\":[],\
             \"targets\":[{}],\"features\":{{}},\"manifest_path\":\"{manifest}\"}}]}}\r\n",
            targets.join(",")
        )
    }

    fn makes(&mut self, profile: Profile, options: &Options<'_>) {
        self.makes_bytes(profile, &exe(options));
    }

    fn makes_bytes(&mut self, profile: Profile, bytes: &[u8]) {
        let built = self.built("hello.exe", profile);
        let line = self.cargo_build(profile);
        self.fake
            .effect(&cargo_tool("cargo.exe"), &line, &built, bytes);
    }

    fn packs(&mut self, code: i32) {
        let archive = format!("{ARCHIVE_NAME}.zip");
        let line = tar_arguments(&archive);
        let place = work_folder("release").join(&archive);
        self.fake
            .replace_answer(&system32("tar.exe"), &line, Captured::exited(code, "", ""))
            .effect(&system32("tar.exe"), &line, &place, b"packed");
    }

    fn build_for(
        &self,
        options: &BuildOptions,
        purpose: Purpose,
    ) -> (Result<Built, Failure>, Recorder) {
        let console = Recorder::default();
        let request = Request {
            options,
            purpose,
            verbose: false,
            system: &self.fake,
            console: &console,
        };
        (windows::build(&request), console)
    }

    fn builds(&self, options: &BuildOptions) -> Recorder {
        let (outcome, console) = self.build_for(options, Purpose::Ship);
        if let Err(failure) = outcome {
            panic!("{failure}");
        }
        console
    }

    fn refuses(&self, options: &BuildOptions) -> Failure {
        let (outcome, _) = self.build_for(options, Purpose::Ship);
        outcome.map(drop).expect_err("refused")
    }

    fn runs(&self, options: &RunOptions) -> (Result<(), Failure>, Recorder) {
        let console = Recorder::default();
        let outcome = launch::run(options, false, &self.fake, &console);
        (outcome, console)
    }

    fn ran(&self) -> Vec<String> {
        let name = |run: &Invocation| {
            let program = run.program().file_name().expect("a name");
            let line = run.command_line();
            let (_, arguments) = line.split_at(run.program().as_os_str().len());
            format!("{}{arguments}", program.to_string_lossy())
        };
        self.fake.invocations().iter().map(name).collect()
    }

    fn files_in(&self, path: &str) -> Vec<String> {
        let folder = below(ROOT, path);
        self.fake
            .file_paths()
            .iter()
            .filter_map(|file| file.strip_prefix(&folder).ok())
            .map(|file| in_unix_form(&file.to_string_lossy()))
            .collect()
    }
}

fn json(path: &Path) -> String {
    text_of(path).replace('\\', "\\\\")
}

fn tar_arguments(archive: &str) -> [&str; 9] {
    [
        "-a",
        "-c",
        "--uid",
        "0",
        "--gid",
        "0",
        "-f",
        archive,
        ARCHIVE_NAME,
    ]
}

fn work_folder(profile: &str) -> PathBuf {
    let name = format!(".{profile}.1-0.framebind-tmp");
    below(ROOT, "target/desktop/windows").join(name)
}

fn options(profile: Profile) -> BuildOptions {
    BuildOptions {
        platform: Platform::Windows,
        profile,
        ..BuildOptions::default()
    }
}

fn shown(path: &str) -> String {
    in_unix_form(&text_of(&below(ROOT, path)))
}

fn failure_of(profile: Profile, changed: &Options<'_>) -> String {
    let mut machine = Machine::new();
    machine.packs(0);
    machine.makes(profile, changed);
    let failure = machine.refuses(&options(profile));
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    let left = machine.files_in("target/desktop/windows");
    assert!(!left.iter().any(|file| file.ends_with(".exe")), "{left:?}");
    failure.to_string()
}

#[test]
fn windows_builds_on_windows_only() {
    for os in [Os::MacOs, Os::Linux] {
        let fake = FakeSystem::new(os);
        let request = Request {
            options: &options(Profile::Debug),
            purpose: Purpose::Ship,
            verbose: false,
            system: &fake,
            console: &Recorder::default(),
        };
        let failure = windows::build(&request).map(drop).expect_err("refused");
        assert_eq!(failure.outcome(), Outcome::Setup);
        assert_eq!(
            failure.to_string(),
            "Windows apps build on a Windows machine; the guide's desktop section says why"
        );
        assert!(fake.invocations().is_empty());
    }
}

#[test]
fn a_debug_build_makes_these_calls() {
    let machine = Machine::new();
    let console = machine.builds(&options(Profile::Debug));
    let ran = machine.ran();
    let cargo: Vec<&String> = ran.iter().filter(|line| !line.starts_with("reg")).collect();
    assert_eq!(
        cargo,
        [
            "rustc.exe -vV",
            &format!(
                "vswhere.exe {}",
                searches("Microsoft.VisualStudio.Component.VC.Tools.x86.x64")[0].join(" ")
            ),
            &format!("cargo.exe fetch --locked --target {X64}"),
            "cargo.exe pkgid --locked --offline framebind-desktop",
            &format!("cargo.exe {}", METADATA.join(" ")),
            &format!("cargo.exe build --locked -p hello-desktop --target {X64} {MESSAGES}"),
        ]
    );
    let size = exe(&good(Profile::Debug)).len();
    let app = shown("target/desktop/windows/debug/hello.exe");
    assert_eq!(
        console.out(),
        format!("ok cargo\nok program\nsize: {size} bytes\nAPP: {app}\n")
    );
    assert_eq!(console.err(), "");
}

#[test]
fn the_settings_and_resources_reach_cargo() {
    let mut machine = Machine::new();
    machine
        .fake
        .variable("RUSTFLAGS", "SECRET")
        .variable("LINK", "/SECRET");
    let console = machine.builds(&options(Profile::Debug));
    let cargo = machine.fake.invocations().pop().expect("cargo ran");
    let resources = below(ROOT, "target/desktop/windows/hello.res");
    let set: Vec<(&str, &str)> = cargo
        .variables_set()
        .iter()
        .skip(1)
        .map(|(name, value)| (name.as_str(), value.to_str().expect("UTF-8")))
        .collect();
    assert_eq!(
        set,
        [
            ("RUSTUP_AUTO_INSTALL", "0"),
            ("FRAMEBIND_DESKTOP_TITLE", "Hello App"),
            ("FRAMEBIND_DESKTOP_APP_ID", "com.example.hello_app"),
            ("FRAMEBIND_WINDOWS_RESOURCES", text_of(&resources).as_str()),
        ]
    );
    let removed = cargo.variables_removed();
    for name in ["RUSTFLAGS", "LINK", "_LINK_"] {
        assert!(removed.contains(&name.to_owned()), "{name}");
    }
    assert!(removed.contains(&"CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS".to_owned()));
    assert!(
        console
            .err()
            .starts_with("note: this build does not use RUSTFLAGS, LINK of")
    );
    assert!(!console.err().contains("SECRET"));
    let written = machine.fake.read(&resources).expect("the resource file");
    let title: Vec<u8> = "Hello App"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert!(written.windows(title.len()).any(|bytes| bytes == title));
}

/// cargo links again when the time of the file changes.
#[test]
fn the_resource_file_is_written_when_it_changes() {
    let mut machine = Machine::new();
    let resources = below(ROOT, "target/desktop/windows/hello.res");
    machine.builds(&options(Profile::Debug));
    let first = machine.fake.read(&resources).expect("written");
    let renames = machine.fake.renames();
    assert!(renames.iter().any(|(_, to)| *to == resources));
    machine.builds(&options(Profile::Debug));
    let again = machine.fake.renames();
    let written = again.iter().filter(|(_, to)| *to == resources).count();
    assert_eq!(written, 1, "written once in two builds");
    let settings = SETTINGS.replace("Hello App", "Other App");
    let file = below(ROOT, "framebind-desktop.properties");
    machine.fake.file(&file, settings.as_bytes());
    machine.builds(&options(Profile::Debug));
    assert!(machine.fake.read(&resources).expect("written") != first);
}

#[test]
fn a_setup_is_refused_before_cargo_builds() {
    type Change = fn(&mut Machine);
    let cases: [(Change, &str); 11] = [
        (
            |machine| {
                machine.fake.file(
                    &below(ROOT, "framebind-desktop.properties"),
                    SETTINGS.replace("linux,windows", "linux").as_bytes(),
                );
            },
            "desktop.platforms in framebind-desktop.properties has no windows",
        ),
        (
            |machine| machine.answers("rustc.exe", &["-vV"], "host: i686-pc-windows-msvc\n"),
            "the app's Rust toolchain is not one for x86_64 or aarch64",
        ),
        (
            |machine| {
                machine.fake.remove(Path::new(&vswhere()));
            },
            "Microsoft's C++ build tools are not found",
        ),
        (
            |machine| {
                machine.fake.remove(&below(KITS, "Lib"));
            },
            "no Windows SDK from 10.0.17763 on",
        ),
        (
            |machine| {
                machine
                    .fake
                    .remove(&below(ROOT, "crates/hello-desktop/icon.ico"));
            },
            "the desktop crate has no icon.ico beside its Cargo.toml",
        ),
        (
            |machine| {
                let icon = below(ROOT, "crates/hello-desktop/icon.ico");
                machine.fake.link(&icon, Path::new(r"C:\Users\dev\secret"));
            },
            "the desktop crate's icon.ico cannot be read (a link is not followed)",
        ),
        (
            |machine| {
                let icon = below(ROOT, "crates/hello-desktop/icon.ico");
                machine.fake.file(&icon, &vec![0; 1024 * 1024 + 1]);
            },
            "icon.ico is larger than 1 MiB",
        ),
        (
            |machine| {
                let icon = below(ROOT, "crates/hello-desktop/icon.ico");
                machine.fake.file(&icon, b"no icon");
            },
            "icon.ico is not an icon file",
        ),
        (
            |machine| {
                let two = machine.metadata(&["hello", "other"]);
                machine.answers("cargo.exe", &METADATA, &two);
            },
            "the desktop crate has more than one program",
        ),
        (
            |machine| {
                let none = machine.metadata(&[]);
                machine.answers("cargo.exe", &METADATA, &none);
            },
            "desktop.crate must name a package with one program",
        ),
        (
            |machine| {
                let device = machine.metadata(&["CON"]);
                machine.answers("cargo.exe", &METADATA, &device);
            },
            "the program's name is one Windows keeps for a device",
        ),
    ];
    for (change, sentence) in cases {
        let mut machine = Machine::new();
        change(&mut machine);
        let failure = machine.refuses(&options(Profile::Debug));
        assert!(failure.to_string().starts_with(sentence), "{failure}");
        let wanted = if sentence.contains("program") && !sentence.contains("device") {
            Outcome::StepFailed
        } else {
            Outcome::Setup
        };
        assert_eq!(failure.outcome(), wanted, "{sentence}");
        let built = machine.ran().iter().any(|line| line.contains(" build "));
        assert!(!built, "{sentence}");
    }
}

#[test]
fn a_missing_msvc_target_names_doctor_fix() {
    for (host, triple) in [
        ("x86_64-pc-windows-gnu", X64),
        ("aarch64-pc-windows-gnullvm", ARM64),
    ] {
        let mut machine = Machine::of(host, triple);
        machine.builds(&options(Profile::Debug));
        machine.answers("rustup.exe", &TARGET_LIST, &format!("{host}\r\n"));
        let failure = machine.refuses(&options(Profile::Debug));
        assert_eq!(failure.outcome(), Outcome::Setup);
        assert_eq!(
            failure.to_string(),
            format!(
                "the Rust target {triple} is not installed for 1.101.0; run framebind doctor --fix \
                 to install it"
            )
        );
    }
}

/// cargo reports what is missing, if anything is.
#[test]
fn an_unread_lookup_stops_no_build() {
    let mut machine = Machine::new();
    let refused = Captured::exited(1, "", "");
    machine
        .fake
        .replace_answer(&system32("reg.exe"), &BUILD_QUERY, refused.clone());
    let search = &searches("Microsoft.VisualStudio.Component.VC.Tools.x86.x64")[0];
    machine
        .fake
        .replace_answer(&vswhere(), &words(search), refused);
    machine.builds(&options(Profile::Debug));
}

#[test]
fn an_sdk_rust_does_not_take_is_named() {
    let mut machine = Machine::new();
    let newer = below(KITS, "Lib/10.0.28000.0");
    machine
        .fake
        .file(&below(&newer, "um/x64/kernel32.lib"), b"")
        .folder(&below(&newer, "ucrt"));
    let console = machine.builds(&options(Profile::Debug));
    assert!(
        console
            .err()
            .starts_with("note: Rust links with another Windows SDK"),
        "{}",
        console.err()
    );
}

#[test]
fn a_program_for_arm64_is_checked_as_one() {
    let mut machine = Machine::of(ARM64, ARM64);
    machine.builds(&options(Profile::Debug));
    machine.makes(Profile::Debug, &good(Profile::Debug));
    assert_eq!(
        machine.refuses(&options(Profile::Debug)).to_string(),
        "the program cannot be checked: the binary is for another processor"
    );
}

#[test]
fn a_vcruntime_import_names_the_static_runtime() {
    for dll in [
        "VCRUNTIME140.dll",
        "vcruntime140_1d.dll",
        "MSVCP140.dll",
        "msvcr120.dll",
        "ucrtbase.dll",
        "api-ms-win-crt-runtime-l1-1-0.dll",
        "vcomp140.dll",
        "vccorlib140.dll",
        "mfc140u.dll",
        "mfcm140.dll",
        "atl110.dll",
    ] {
        let mut machine = Machine::new();
        machine
            .fake
            .file(Path::new(&system32(&dll.to_lowercase())), b"");
        machine.makes(
            Profile::Debug,
            &Options {
                dlls: &["KERNEL32.dll", dll],
                ..good(Profile::Debug)
            },
        );
        let failure = machine.refuses(&options(Profile::Debug)).to_string();
        let wanted = format!("the program needs {}, a part of", dll.to_lowercase());
        assert!(failure.starts_with(&wanted), "{failure}");
        assert!(failure.contains("target-feature=+crt-static"), "{failure}");
    }
}

#[test]
fn an_unlisted_import_warns_when_this_pc_has_it() {
    // These belong to Windows, whatever their names start with.
    for name in [
        "bcrypt.dll",
        "msvcrt.dll",
        "msvcp60.dll",
        "msvcp110_win.dll",
        "msvcp_win.dll",
        "mfc42.dll",
        "mfcore.dll",
        "atl.dll",
        "atlthunk.dll",
    ] {
        let mut machine = Machine::new();
        machine.packs(0);
        machine.makes(
            Profile::Release,
            &Options {
                dlls: &["KERNEL32.dll", name],
                ..good(Profile::Release)
            },
        );
        let failure = machine.refuses(&options(Profile::Release));
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        let wanted = format!("the program needs {name}, which is not in this PC's System32");
        assert!(failure.to_string().starts_with(&wanted), "{failure}");
        machine.fake.file(Path::new(&system32(name)), b"");
        let warning = machine.builds(&options(Profile::Release)).err();
        let wanted = format!("warning: the program needs {name}, which is not one of");
        assert!(warning.starts_with(&wanted), "{warning}");
        assert_eq!(warning.lines().count(), 1);
    }
}

/// An API set is not a file.
#[test]
fn an_unknown_api_set_warns() {
    let sets = [
        "KERNEL32.dll",
        "api-ms-win-core-path-l1-1-0.dll",
        "ext-ms-win-ntuser-window-l1-1-0.dll",
    ];
    let mut machine = Machine::new();
    machine.makes(
        Profile::Debug,
        &Options {
            dlls: &sets,
            ..good(Profile::Debug)
        },
    );
    let warnings = machine.builds(&options(Profile::Debug)).err();
    assert_eq!(warnings.lines().count(), 2, "{warnings}");
    for set in &sets[1..] {
        assert!(warnings.contains(set), "{warnings}");
    }
}

#[test]
fn a_delay_import_fails_whatever_its_name() {
    for name in ["dwmapi.dll", "other.dll", "vcruntime140.dll"] {
        let failure = failure_of(
            Profile::Debug,
            &Options {
                delay_dlls: &[name],
                ..good(Profile::Debug)
            },
        );
        let wanted = format!("the program delay-loads {name}, ");
        assert!(failure.starts_with(&wanted), "{failure}");
        assert!(failure.contains("/DELAYLOAD"), "{failure}");
    }
}

#[test]
fn an_import_by_a_path_fails_the_build() {
    for name in [
        r"..\other.dll",
        "lib/other.dll",
        "c:other.dll",
        r"\\server\share\x.dll",
    ] {
        let mut machine = Machine::new();
        machine.fake.file(Path::new(&system32(name)), b"");
        machine.makes(
            Profile::Debug,
            &Options {
                dlls: &["KERNEL32.dll", name],
                ..good(Profile::Debug)
            },
        );
        let failure = machine.refuses(&options(Profile::Debug)).to_string();
        let wanted = format!("the program names the DLL {name} by a path");
        assert!(failure.starts_with(&wanted), "{failure}");
    }
}

#[test]
fn a_list_without_kernel32_was_not_read_whole() {
    let failure = failure_of(
        Profile::Debug,
        &Options {
            dlls: &[],
            ..good(Profile::Debug)
        },
    );
    assert_eq!(failure, "the program's list of DLLs lacks kernel32.dll");
}

#[test]
fn every_listed_dll_passes() {
    let mut machine = Machine::new();
    let listed = Options {
        dlls: &WINDOWS_SYSTEM_DLLS,
        ..good(Profile::Debug)
    };
    machine.makes(Profile::Debug, &listed);
    machine.builds(&options(Profile::Debug));
    for name in WINDOWS_SYSTEM_DLLS {
        assert_eq!(name, name.to_ascii_lowercase(), "the reader's form");
    }
}

/// With 0x200 beside it, the program's own folder would be searched too.
#[test]
fn a_missing_load_flag_fails_the_build() {
    let search_own_folder = LOAD_LIBRARY_SEARCH_SYSTEM32 | 0x0200;
    for load_config in [
        None,
        Some((LOAD_CONFIG_BYTES, 0)),
        Some((LOAD_CONFIG_BYTES, search_own_folder)),
    ] {
        for profile in [Profile::Debug, Profile::Release] {
            let changed = Options {
                load_config,
                ..good(profile)
            };
            let failure = failure_of(profile, &changed);
            assert!(
                failure.starts_with("a DLL beside the program could load in place of Windows' own"),
                "{failure}"
            );
            assert!(failure.contains("/DEPENDENTLOADFLAG:0x800"), "{failure}");
        }
    }
}

#[test]
fn a_console_release_build_fails() {
    let changed = Options {
        subsystem: SUBSYSTEM_CONSOLE,
        ..good(Profile::Release)
    };
    let failure = failure_of(Profile::Release, &changed);
    assert!(
        failure.starts_with("the release program opens a console window"),
        "{failure}"
    );
}

#[test]
fn a_missing_version_resource_fails() {
    for resources in [None, Some(&[3, 24][..]), Some(&[3, 16])] {
        let changed = Options {
            resources,
            ..good(Profile::Debug)
        };
        let failure = failure_of(Profile::Debug, &changed);
        assert!(
            failure.starts_with("the program has no version information"),
            "{failure}"
        );
        assert!(failure.contains("FRAMEBIND_WINDOWS_RESOURCES"), "{failure}");
    }
}

#[test]
fn a_release_names_no_folder_of_its_pdb() {
    let pdb = Some(&br"C:\Users\dev\hello.pdb"[..]);
    let failure = failure_of(
        Profile::Release,
        &Options {
            pdb,
            ..good(Profile::Release)
        },
    );
    assert!(
        failure.starts_with("the release program holds the folder of its PDB file"),
        "{failure}"
    );
    assert!(!failure.contains("dev"), "{failure}");
    let mut machine = Machine::new();
    let changed = Options {
        pdb,
        ..good(Profile::Debug)
    };
    machine.makes(Profile::Debug, &changed);
    machine.builds(&options(Profile::Debug));
}

#[test]
fn a_file_that_is_no_exe_fails_the_build() {
    let mut machine = Machine::new();
    machine.makes_bytes(Profile::Debug, &[b'#'; 100]);
    assert_eq!(
        machine.refuses(&options(Profile::Debug)).to_string(),
        "the program cannot be checked: the file is not a PE file"
    );
}

#[test]
fn the_folder_holds_the_exe_alone() {
    let mut machine = Machine::new();
    machine.packs(0);
    let old = below(ROOT, "target/desktop/windows/release/old.dll");
    machine.fake.file(&old, b"left over");
    machine
        .fake
        .file(&machine.built("hello.pdb", Profile::Release), b"symbols");
    machine.builds(&options(Profile::Release));
    assert_eq!(
        machine.files_in("target/desktop/windows"),
        [
            "hello-0.2.0-windows-x86_64.zip",
            "hello.res",
            "release/hello.exe"
        ]
    );
}

#[test]
fn the_assets_ship_beside_the_exe() {
    let mut machine = Machine::new();
    machine.packs(0);
    machine
        .fake
        .file(&below(ROOT, "assets/images/beach.jpg"), b"a beach");
    let packed = work_folder("release").join(ARCHIVE_NAME);
    machine
        .fake
        .watch(&below(packed, "assets/images/beach.jpg"));
    let console = machine.builds(&options(Profile::Release));
    assert!(console.out().contains("\nok assets\nok archive\n"));
    let release = "target/desktop/windows/release";
    assert_eq!(
        machine.files_in(release),
        ["assets/images/beach.jpg", "hello.exe"]
    );
    let at_tar = machine.fake.watched_at_runs().pop().expect("tar ran");
    assert!(at_tar[0].is_some(), "the archive has them");
    machine.fake.remove(&below(ROOT, "assets"));
    machine.builds(&options(Profile::Release));
    assert_eq!(machine.files_in(release), ["hello.exe"]);
}

#[test]
fn a_release_writes_the_zip() {
    let mut machine = Machine::new();
    machine.packs(0);
    let archive = format!("{ARCHIVE_NAME}.zip");
    machine
        .fake
        .variable("TAR_WRITER_OPTIONS", "zip:compression=store");
    let console = machine.builds(&options(Profile::Release));
    let tar = machine.fake.invocations().pop().expect("tar ran");
    assert_eq!(tar.program(), Path::new(&system32("tar.exe")));
    assert_eq!(tar.arguments(), tar_arguments(&archive));
    assert_eq!(tar.folder(), work_folder("release"));
    assert_eq!(tar.variables_removed(), ["TAR_WRITER_OPTIONS"]);
    // The folder has the archive's name while it is packed.
    let packed = work_folder("release").join(ARCHIVE_NAME);
    let renames = machine.fake.renames();
    assert!(renames.iter().any(|(_, to)| *to == packed), "{renames:?}");
    let size = exe(&good(Profile::Release)).len();
    let app = shown("target/desktop/windows/release/hello.exe");
    let place = shown(&format!("target/desktop/windows/{archive}"));
    assert_eq!(
        console.out(),
        format!(
            "ok cargo\nok program\nok archive\nsize: {size} bytes\nAPP: {app}\nARCHIVE: {place}\n"
        )
    );
}

#[test]
fn a_release_needs_tar_before_any_tool() {
    let mut machine = Machine::new();
    machine.fake.remove(Path::new(&system32("tar.exe")));
    let failure = machine.refuses(&options(Profile::Release));
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert!(failure.to_string().contains("tar.exe"));
    assert!(machine.ran().is_empty());
    machine.builds(&options(Profile::Debug));
}

#[test]
fn a_failed_tar_leaves_no_archive() {
    let mut machine = Machine::new();
    machine.packs(0);
    machine.builds(&options(Profile::Release));
    machine.packs(1);
    let failure = machine.refuses(&options(Profile::Release));
    assert!(failure.to_string().starts_with("tar.exe could not pack"));
    assert_eq!(
        machine.files_in("target/desktop/windows"),
        ["hello.res", "release/hello.exe"]
    );
}

#[test]
fn a_users_folder_in_the_exe_warns() {
    for (path, warns) in [
        (r"C:\Users\dev\.cargo\registry\src\x.rs", true),
        (r"c:/work/hello/crates\hello\src\lib.rs", true),
        (r"/rustc/0a1b\library\std\src\path.rs", false),
    ] {
        let mut machine = Machine::new();
        machine.packs(0);
        let mut program = exe(&good(Profile::Release));
        program.extend_from_slice(path.as_bytes());
        machine.makes_bytes(Profile::Release, &program);
        let warning = machine.builds(&options(Profile::Release)).err();
        assert_eq!(
            warning.starts_with("warning: the program holds a path"),
            warns,
            "{path}"
        );
        assert!(!warning.contains("dev"), "{warning}");
    }
}

#[test]
fn allow_screenshots_turns_the_host_feature_on() {
    let mut machine = Machine::new();
    let mut line = machine.cargo_build(Profile::Debug);
    let end = line.len() - 1;
    line.splice(
        end..end,
        ["--features", "framebind-desktop/allow-screenshots"],
    );
    let report = machine.report("hello.exe", Profile::Debug);
    machine.answers("cargo.exe", &line, &report);
    let built = machine.built("hello.exe", Profile::Debug);
    machine.fake.effect(
        &cargo_tool("cargo.exe"),
        &line,
        &built,
        &exe(&good(Profile::Debug)),
    );
    let allowed = BuildOptions {
        allow_screenshots: true,
        ..options(Profile::Debug)
    };
    let printed = machine.builds(&allowed).out();
    assert!(printed.starts_with("Screen captures show this build's window"));
    let feature = "--features framebind-desktop/allow-screenshots";
    let cargo = machine.ran().pop().expect("cargo ran");
    assert!(cargo.contains(feature), "{cargo}");
    let plain = machine.builds(&options(Profile::Debug)).out();
    assert!(!plain.contains("Screen captures"));
    let cargo = machine.ran().pop().expect("cargo ran");
    assert!(!cargo.contains("--features"), "{cargo}");
}

/// A virus scanner may hold a new file open.
#[test]
fn a_busy_folder_is_tried_again() {
    let mut machine = Machine::new();
    machine.builds(&options(Profile::Debug));
    let place = below(ROOT, "target/desktop/windows/debug");
    machine.fake.busy(&place, 2);
    machine.builds(&options(Profile::Debug));
    // `ErrorKind` has no name for these two errors.
    machine.fake.locked(&place, 1, 33);
    machine.builds(&options(Profile::Debug));
    assert_eq!(machine.fake.pauses(), [Duration::from_millis(100); 3]);

    machine.fake.busy(&place, u32::MAX);
    let failure = machine.refuses(&options(Profile::Debug));
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(
        failure.to_string(),
        "target/desktop/windows/debug cannot be written: close the app if it still runs, and check \
         that you may write in the folder"
    );
    let tries = usize::try_from(MAX_BUSY_TRIES).expect("small");
    assert_eq!(machine.fake.pauses().len(), 3 + tries);
    assert_eq!(
        machine.files_in("target/desktop/windows"),
        ["debug/hello.exe", "hello.res"]
    );
}

fn made_archive() -> PathBuf {
    work_folder("release").join(format!("{ARCHIVE_NAME}.zip"))
}

#[test]
fn an_archive_held_open_is_tried_again() {
    let mut machine = Machine::new();
    machine.packs(0);
    machine.fake.locked(&made_archive(), 2, 32);
    machine.builds(&options(Profile::Release));
    assert_eq!(machine.fake.pauses().len(), 2);

    machine.fake.locked(&made_archive(), u32::MAX, 32);
    let failure = machine.refuses(&options(Profile::Release));
    assert!(
        failure
            .to_string()
            .starts_with("the new archive cannot be put beside target/desktop/windows/release"),
        "{failure}"
    );
    assert_eq!(
        machine.files_in("target/desktop/windows"),
        ["hello.res", "release/hello.exe"]
    );
    let mut machine = Machine::new();
    machine.packs(0);
    machine.fake.locked(&made_archive(), u32::MAX, 5_000);
    machine.refuses(&options(Profile::Release));
    assert!(machine.fake.pauses().is_empty());
}

#[test]
fn the_last_good_folder_is_put_back_or_kept() {
    let place = below(ROOT, "target/desktop/windows/debug");
    let old = place.join("last-good");
    let new = work_folder("debug").join("debug");
    let moved = work_folder("debug").join("old-0");
    let mut machine = Machine::new();
    machine.fake.file(&old, b"");
    // The new folder stays locked, the old one is free again soon.
    machine.fake.busy(&new, u32::MAX).busy(&moved, 3);
    let failure = machine.refuses(&options(Profile::Debug)).to_string();
    assert!(
        failure.contains("close the app if it still runs"),
        "{failure}"
    );
    assert_eq!(
        machine.files_in("target/desktop/windows"),
        ["debug/last-good", "hello.res"]
    );
    // Both stay locked.
    machine.fake.busy(&new, u32::MAX).busy(&moved, u32::MAX);
    let failure = machine.refuses(&options(Profile::Debug)).to_string();
    let kept = "target/desktop/windows/.debug.1-0.framebind-tmp/old-0";
    assert!(
        failure.ends_with(&format!("it is whole in {kept}")),
        "{failure}"
    );
    assert!(machine.fake.exists(&moved.join("last-good")));
}

#[test]
fn a_work_folder_that_stays_is_named() {
    let mut machine = Machine::new();
    machine.fake.undeletable(&work_folder("debug"));
    let console = machine.builds(&options(Profile::Debug));
    let note = "note: target/desktop/windows/.debug.1-0.framebind-tmp cannot be removed";
    assert!(console.err().starts_with(note), "{}", console.err());
    assert!(console.out().contains("\nAPP: "));
}

#[test]
fn a_large_resource_file_is_compared_whole() {
    let mut machine = Machine::new();
    let icon = ico(&[(0, png(256, 1024 * 1024 - 22))]);
    let file = below(ROOT, "crates/hello-desktop/icon.ico");
    machine.fake.file(&file, &icon);
    let resources = below(ROOT, "target/desktop/windows/hello.res");
    let written = |machine: &Machine| {
        let renames = machine.fake.renames();
        renames.iter().filter(|(_, to)| *to == resources).count()
    };
    machine.builds(&options(Profile::Debug));
    machine.builds(&options(Profile::Debug));
    assert_eq!(written(&machine), 1);
    // The same length, with another last byte.
    let mut other = icon;
    *other.last_mut().expect("bytes") ^= 1;
    machine.fake.file(&file, &other);
    machine.builds(&options(Profile::Debug));
    assert_eq!(written(&machine), 2);
}

/// Windows answers "access denied" and not "already exists".
#[test]
fn a_folder_put_there_in_between_is_replaced() {
    let mut machine = Machine::new();
    machine.builds(&options(Profile::Debug));
    let place = below(ROOT, "target/desktop/windows/debug");
    let theirs = place.join("theirs");
    machine.fake.rival(&place, &theirs).rival(&place, &theirs);
    machine.fake.denies_taken_places();
    machine.builds(&options(Profile::Debug));
    assert_eq!(
        machine.files_in("target/desktop/windows"),
        ["debug/hello.exe", "hello.res"]
    );
    assert!(machine.fake.pauses().is_empty());
}

const PROGRAM: &str = "target/desktop/windows/debug/hello.exe";
const PASS: &str = "fonts=1\r\npresented=1\r\nrest_frames=0 rest_cpu_ticks=0\r\n";

fn started(profile: Profile, check: bool, answer: Captured) -> (Machine, RunOptions) {
    let mut machine = Machine::new();
    let path = match profile {
        Profile::Debug => below(ROOT, PROGRAM),
        Profile::Release => below(ROOT, "target/desktop/windows/release/hello.exe"),
    };
    let arguments: &[&str] = if check { &["--check"] } else { &[] };
    machine.fake.answer(&text_of(&path), arguments, answer);
    let options = RunOptions {
        platform: Platform::Windows,
        profile,
        check,
        ..RunOptions::default()
    };
    (machine, options)
}

/// A release program has no console to write to.
#[test]
fn a_run_hands_the_log_over() {
    for (profile, sentence) in [
        (
            Profile::Debug,
            "Starting the app; its log follows, and Ctrl-C ends it.\n",
        ),
        (
            Profile::Release,
            "Starting the app; its log follows. Close its window to end it: Ctrl-C ends framebind \
             alone, since a release program has no console.\n",
        ),
    ] {
        let answer = Captured::exited(0, "", "first\r\nlast\r\n");
        let (mut machine, options) = started(profile, false, answer);
        machine.fake.variable("FRAMEBIND_RENDERER", "SECRET");
        let (outcome, console) = machine.runs(&options);
        assert_eq!(outcome, Ok(()));
        assert_eq!(console.err(), "first\nlast\n");
        assert!(console.out().ends_with(sentence), "{}", console.out());
        let (mode, app) = machine.fake.recorded().pop().expect("a run");
        assert_eq!(mode, RunMode::LinesWithin(None));
        assert_eq!(app.folder(), Path::new(ROOT));
        assert!(app.variables_set().is_empty() && app.variables_removed().is_empty());
        assert!(!machine.ran().iter().any(|line| line.starts_with("tar")));
    }
}

#[test]
fn windows_exit_codes_have_their_sentences() {
    for (code, sentence) in [
        (2, "the app refused to start; its line above says why"),
        (
            3,
            "neither Direct3D 11 nor Vulkan started; framebind doctor checks both",
        ),
        (
            4,
            "the app's window or its event loop failed; its line above says why",
        ),
        (101, "the app panicked"),
        (7, "the app ended with exit code 7"),
        (
            0xC000_0135_u32.cast_signed(),
            "the app ended with Windows' error 0xC0000135",
        ),
    ] {
        let (machine, options) = started(Profile::Debug, false, Captured::exited(code, "", ""));
        let failure = machine.runs(&options).0.expect_err("failed");
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        assert_eq!(failure.to_string(), sentence);
    }
}

#[test]
fn a_windows_check_reads_the_same_lines() {
    let (mut machine, options) = started(Profile::Release, true, Captured::exited(0, "", PASS));
    let (outcome, console) = machine.runs(&options);
    assert_eq!(outcome, Ok(()));
    assert!(console.out().ends_with("ok check\n"));
    let (mode, _) = machine.fake.recorded().pop().expect("a run");
    assert_eq!(mode, RunMode::LinesWithin(Some(MAX_CHECK_RUN_MS)));
    let program = below(ROOT, "target/desktop/windows/release/hello.exe");
    machine.fake.endless(&text_of(&program), &["--check"]);
    let failure = machine.runs(&options).0.expect_err("failed");
    assert_eq!(
        failure.to_string(),
        "the check failed: the app did not end within 20 s"
    );
}

#[test]
fn no_line_prints_a_setting_or_a_path() {
    let mut machine = Machine::new();
    machine.packs(0);
    let settings = SETTINGS.replace("Hello App", "SECRET Title");
    let file = below(ROOT, "framebind-desktop.properties");
    machine.fake.file(&file, settings.as_bytes());
    machine.fake.variable("CARGO_HOME", r"C:\SECRET\cargo");
    let console = machine.builds(&options(Profile::Release));
    let printed = console.out() + &console.err();
    assert!(!printed.contains("SECRET"), "{printed}");
    assert!(!printed.contains("com.example"), "{printed}");
}

const CERTIFICATE: &str = "SECRET Software";
const THUMBPRINT: &str = "0123456789abcdef0123456789ABCDEF01234567";
const TIMESTAMP: &str = "http://timestamp.digicert.com";

fn signed(name: &str) -> BuildOptions {
    BuildOptions {
        sign: Some(name.to_owned()),
        ..options(Profile::Release)
    }
}

fn signtool() -> String {
    text_of(&below(KITS, "bin/10.0.26100.0/x64/signtool.exe"))
}

/// The program in the work folder.
fn new_program() -> PathBuf {
    below(work_folder("release"), "release/hello.exe")
}

fn sign_arguments(by: &'static str, name: &str, server: &str) -> Vec<String> {
    let program = text_of(&new_program());
    ["sign", "/s", "My", by, name, "/fd", "SHA256", "/tr", server]
        .into_iter()
        .chain(["/td", "SHA256", &program])
        .map(str::to_owned)
        .collect()
}

impl Machine {
    /// Adds a `signtool.exe` that ends with these two codes.
    fn signs(&mut self, arguments: &[String], sign: i32, verify: i32) {
        let program = text_of(&new_program());
        let says = |code| Captured::exited(code, CERTIFICATE, CERTIFICATE);
        self.fake
            .executable(Path::new(&signtool()))
            .replace_answer(&signtool(), &words(arguments), says(sign))
            .effect(&signtool(), &words(arguments), &new_program(), b"signed")
            .replace_answer(&signtool(), &["verify", "/pa", &program], says(verify));
    }
}

#[test]
fn a_signed_release_packs_the_signed_program() {
    for (name, by) in [
        (CERTIFICATE, "/n"),
        (THUMBPRINT, "/sha1"),
        (&THUMBPRINT[1..], "/n"),
        ("g123456789abcdef0123456789abcdef01234567", "/n"),
    ] {
        let mut machine = Machine::new();
        machine.packs(0);
        let arguments = sign_arguments(by, name, TIMESTAMP);
        machine.signs(&arguments, 0, 0);
        machine.fake.watch(&new_program());
        let console = machine.builds(&signed(name));
        let runs = machine.fake.invocations();
        let [.., cargo, sign, verify, tar] = &runs[..] else {
            panic!("{runs:?}");
        };
        assert_eq!(cargo.program(), Path::new(&cargo_tool("cargo.exe")));
        assert_eq!(tar.program(), Path::new(&system32("tar.exe")));
        assert_eq!(sign.arguments(), words(&arguments));
        assert_eq!(
            verify.arguments(),
            ["verify", "/pa", &text_of(&new_program())]
        );
        for run in [sign, verify] {
            assert_eq!(run.program(), Path::new(&signtool()));
            assert_eq!(Some(run.folder()), Path::new(&signtool()).parent());
        }
        // The checked program was there before it was signed.
        let noted = machine.fake.watched_at_runs();
        let unsigned = noted[runs.len() - 3][0].as_ref().expect("the program");
        assert_eq!(unsigned.0, exe(&good(Profile::Release)));
        let shipped = below(ROOT, "target/desktop/windows/release/hello.exe");
        assert_eq!(machine.fake.read(&shipped).expect("the program"), b"signed");
        let printed = console.out();
        assert!(
            printed.starts_with(&format!(
                "ok cargo\nok program\ntimestamp: {TIMESTAMP} gets a hash, never the program\n\
                 ok signature\nok archive\nsize: 6 bytes\nAPP: "
            )),
            "{printed}"
        );
        assert!(!printed.contains("SIGNATURE"), "{printed}");
        let printed = printed + &console.err();
        assert!(!printed.contains("SECRET"), "{printed}");
        assert!(!printed.contains("123456789"), "{printed}");
    }
}

#[test]
fn the_settings_name_another_timestamp_server() {
    let server = "https://time.example.com/rfc3161";
    let mut machine = Machine::new();
    machine.packs(0);
    let file = below(ROOT, "framebind-desktop.properties");
    let settings = format!("{SETTINGS}windows.timestamp = {server}\n");
    machine.fake.file(&file, settings.as_bytes());
    machine.signs(&sign_arguments("/n", CERTIFICATE, server), 0, 0);
    let console = machine.builds(&signed(CERTIFICATE));
    assert!(console.out().contains(&format!("timestamp: {server} ")));
}

#[test]
fn a_failed_signature_leaves_the_last_build() {
    let sentences = [
        (1, 0, "signtool could not sign the program;"),
        (2, 0, "signtool could not sign the program;"),
        (0, 1, "signtool verify refused the signature: this computer"),
    ];
    for (sign, verify, sentence) in sentences {
        let mut machine = Machine::new();
        machine.packs(0);
        machine.builds(&options(Profile::Release));
        let before = machine.files_in("target/desktop/windows");
        assert_eq!(before.len(), 3, "{before:?}");
        machine.signs(&sign_arguments("/n", CERTIFICATE, TIMESTAMP), sign, verify);
        let failure = machine.refuses(&signed(CERTIFICATE));
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        let shown = format!("{failure} {failure:?}");
        assert!(shown.starts_with(sentence), "{shown}");
        assert!(!shown.contains("SECRET"), "{shown}");
        assert_eq!(machine.files_in("target/desktop/windows"), before);
        let shipped = below(ROOT, "target/desktop/windows/release/hello.exe");
        assert_eq!(
            machine.fake.read(&shipped).expect("the program"),
            exe(&good(Profile::Release)),
            "the last one"
        );
    }
}

#[test]
fn several_fitting_certificates_need_the_thumbprint() {
    let mut machine = Machine::new();
    machine.signs(&sign_arguments("/n", CERTIFICATE, TIMESTAMP), 1, 0);
    let failure = machine.refuses(&signed(CERTIFICATE)).to_string();
    assert!(
        failure.contains("when more than one does, give the thumbprint, 40 hex digits"),
        "{failure}"
    );
    let ran = machine.ran();
    assert!(!ran.iter().any(|run| run.starts_with("tar.exe")), "{ran:?}");
}

#[test]
fn a_program_that_fails_its_check_is_not_signed() {
    let mut machine = Machine::new();
    machine.makes(
        Profile::Release,
        &Options {
            subsystem: SUBSYSTEM_CONSOLE,
            ..good(Profile::Release)
        },
    );
    machine.signs(&sign_arguments("/n", CERTIFICATE, TIMESTAMP), 0, 0);
    machine.refuses(&signed(CERTIFICATE));
    let ran = machine.ran();
    assert!(
        !ran.iter().any(|run| run.starts_with("signtool")),
        "{ran:?}"
    );
}

#[test]
fn a_signed_release_needs_signtool_before_cargo_runs() {
    let mut missing = Machine::new();
    // Neither PATH nor the current folder is looked at.
    missing
        .fake
        .executable(Path::new(&cargo_tool("signtool.exe")))
        .executable(&below(ROOT, "signtool.exe"));
    let mut unread = Machine::new();
    unread.signs(&sign_arguments("/n", CERTIFICATE, TIMESTAMP), 0, 0);
    let refused = Captured::exited(1, "", "");
    unread
        .fake
        .replace_answer(&system32("reg.exe"), &BUILD_QUERY, refused);
    for (machine, sentence) in [
        (missing, "signtool.exe is not in the Windows SDK of this PC"),
        (unread, "the Windows SDK's folder cannot be read"),
    ] {
        let failure = machine.refuses(&signed(CERTIFICATE));
        assert_eq!(failure.outcome(), Outcome::Setup);
        assert!(failure.to_string().starts_with(sentence), "{failure}");
        let ran = machine.ran();
        assert!(!ran.iter().any(|run| run.starts_with("cargo")), "{ran:?}");
    }
}

#[test]
fn a_build_without_sign_never_looks_for_signtool() {
    let mut machine = Machine::new();
    machine.packs(0);
    let before = {
        machine.builds(&options(Profile::Release));
        machine.ran()
    };
    let mut machine = Machine::new();
    machine.packs(0);
    machine.signs(&sign_arguments("/n", CERTIFICATE, TIMESTAMP), 0, 0);
    machine.builds(&options(Profile::Release));
    assert_eq!(machine.ran(), before);
    assert!(!before.iter().any(|run| run.starts_with("signtool")));
}
