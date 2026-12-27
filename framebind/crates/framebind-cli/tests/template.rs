//! The template-builds test: `framebind create` writes an app, and its Rust half builds and
//! tests against this repository's crates, for the development machine (`cargo test`), for
//! Android (`cargo ndk`, arm64-v8a) and, on a Mac, for the Mac (`cargo build` of the Apple crate
//! for `aarch64-apple-darwin`). The Gradle half is proved by the exit test on the tool; the
//! Swift shell and the Apple bundle are not built here. A test of its own builds and starts the
//! desktop program for the machine it runs on, and needs no NDK; another compiles the Windows
//! build script alone and runs it with cargo's variables, on any machine; and one asks cargo to
//! plan the release build of an app for each platform, for the crates its profile names. On Linux one
//! more runs the tool's own `build linux` and `run linux --check`, and on Windows one runs their twins
//! and puts false DLLs beside the program.
//!
//! The ones that build and the one that plans are ignored by default: a cold build compiles the
//! framework and takes minutes, and the plan needs the crates of every platform in the local
//! registry. Run them with
//! `cargo test -p framebind-cli --test template -- --ignored` after a change to the template.
//! It builds what the repository holds now, so while another change to a crate it names is
//! unfinished, a failure from that crate's state is that change's.
//!
//! Offline throughout: every third-party crate is read from the local registry cache, which the
//! framework's own builds fill, and a cache miss fails the test. The released framework crates
//! have no registry release to resolve, so `--config 'patch.crates-io.<crate>.path=...'` lines
//! (checked: they work for a crate absent from the registry) point each at this repository, for
//! each framework crate the template names. The crates those take by path, among them the Android
//! accessibility adapter in `vendor/`, need no line of their own. A `[patch]` applies only in the
//! workspace that declares it, so the lines are arguments of each command, never part of the
//! generated app. Nothing is downloaded and no
//! tool is installed: `RUSTUP_AUTO_INSTALL=0`.
//!
//! The target folders are `<framework>/target/sdk-template`, `target/sdk-template-desktop`,
//! `target/sdk-template-linux` and `target/sdk-template-windows`: two runs at once share them, and one run's cleanup would delete the other's build, so run it
//! once at a time.

mod support;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use support::TempFolder;

/// How many lines of a failed step's standard error the failure message keeps.
const ERROR_TAIL_LINES: usize = 40;

/// The framework's root folder (`framebind/`), two folders above this crate.
fn framework_root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the framework's folder exists");
    // Windows gives the long form (`\\?\C:\...`), which some tools do not take.
    let plain = root.to_str().and_then(|text| text.strip_prefix(r"\\?\"));
    plain.map_or(root.clone(), PathBuf::from)
}

/// A folder removed with what it holds when this drops, so a failed run frees the disk too.
struct RemovedOnDrop(PathBuf);

impl Drop for RemovedOnDrop {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

/// `path` as a TOML basic string, for a `--config` value.
fn toml_string(path: &Path) -> String {
    let text = path.to_str().expect("the path is UTF-8");
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The value of the `framebind --version` line that starts with `label`.
fn pin(label: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
        .arg("--version")
        .output()
        .expect("the framebind binary runs");
    String::from_utf8(output.stdout)
        .expect("--version prints UTF-8")
        .lines()
        .find_map(|line| line.strip_prefix(label)?.strip_prefix(' '))
        .unwrap_or_else(|| panic!("framebind --version prints no `{label}` line"))
        .to_owned()
}

/// The framework crates the generated workspace pins, from its `[workspace.dependencies]`.
fn named_framework_crates(workspace_manifest: &str) -> Vec<String> {
    let mut names: Vec<String> = workspace_manifest
        .lines()
        .filter_map(|line| line.strip_prefix("framebind-")?.split_once(" = ")?.0.into())
        .map(|name: &str| format!("framebind-{name}"))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// One `--config` argument pair per patched crate: each framework crate the template names, at
/// `crates/<name>`.
fn patch_arguments(workspace_manifest: &str) -> Vec<String> {
    let root = framework_root();
    let mut arguments = Vec::new();
    for name in named_framework_crates(workspace_manifest) {
        let folder = root.join("crates").join(&name);
        assert!(folder.is_dir(), "{name}: no crate at the patched path");
        arguments.push("--config".to_owned());
        arguments.push(format!(
            "patch.crates-io.{name}.path={}",
            toml_string(&folder)
        ));
    }
    arguments
}

/// The NDK the Gradle plugin builds with: `ANDROID_NDK_HOME`, else the pinned version under the
/// SDK that `ANDROID_HOME` or the default folder holds.
fn ndk_home() -> PathBuf {
    if let Some(home) = std::env::var_os("ANDROID_NDK_HOME") {
        return PathBuf::from(home);
    }
    let version = pin("ndk");
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let candidates = std::env::var_os("ANDROID_HOME")
        .map(PathBuf::from)
        .into_iter()
        .chain(
            home.into_iter()
                .flat_map(|home| [home.join("Library/Android/sdk"), home.join("Android/Sdk")]),
        );
    for sdk in candidates {
        let ndk = sdk.join("ndk").join(&version);
        if ndk.is_dir() {
            return ndk;
        }
    }
    panic!("the NDK {version} is not installed: set ANDROID_HOME or ANDROID_NDK_HOME");
}

/// The standard error's last lines, for a failure message.
fn error_tail(output: &Output) -> String {
    let error = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = error.lines().collect();
    lines[lines.len().saturating_sub(ERROR_TAIL_LINES)..].join("\n")
}

/// The cargo the test runs under (`CARGO` is set for a test run), else the one on `PATH`.
fn cargo() -> PathBuf {
    std::env::var_os("CARGO").map_or_else(|| PathBuf::from("cargo"), PathBuf::from)
}

/// A cargo command for the generated app: its folder, the target folder of this test, and no
/// download, tool installation or inherited compiler flag.
fn cargo_in(app: &Path, target: &Path) -> Command {
    let mut command = Command::new(cargo());
    command
        .current_dir(app)
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_INCREMENTAL", "0")
        .env("RUSTUP_AUTO_INSTALL", "0")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("CARGO_BUILD_TARGET");
    command
}

/// Runs `command` and fails naming `step`, with the tail of its standard error.
fn succeed(step: &str, command: &mut Command) {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("{step}: cannot start: {error}"));
    assert!(
        output.status.success(),
        "{step}: {}\n{}",
        output.status,
        error_tail(&output)
    );
}

#[test]
#[ignore = "builds the framework twice: run with --ignored after a template change"]
fn the_generated_app_builds_and_tests() {
    let folder = TempFolder::new("template");
    let target = framework_root().join("target/sdk-template");
    let _target_removed = RemovedOnDrop(target.clone());
    let (app, patches) = created_app(&folder, &[]);

    let mut lock = cargo_in(&app, &target);
    lock.args(["generate-lockfile", "--offline"]).args(&patches);
    succeed("cargo generate-lockfile", &mut lock);

    let mut test = cargo_in(&app, &target);
    test.args(["test", "--offline"]).args(&patches);
    succeed("cargo test", &mut test);

    let mut build = cargo_in(&app, &target);
    build
        .env("ANDROID_NDK_HOME", ndk_home())
        .args(["ndk", "-t", "arm64-v8a", "--platform", &pin("min-sdk")])
        .args(["build", "--offline"])
        .args(&patches);
    succeed("cargo ndk build", &mut build);
    let library = target.join("aarch64-linux-android/debug/libhello_android.so");
    assert!(library.is_file(), "the build wrote no libhello_android.so");

    if cfg!(target_os = "macos") {
        let mut apple = cargo_in(&app, &target);
        apple
            .args(["build", "--offline", "--target", "aarch64-apple-darwin"])
            .args(["-p", "hello-apple"])
            .args(&patches);
        succeed("cargo build of the Apple crate", &mut apple);
        let archive = target.join("aarch64-apple-darwin/debug/libhello_apple.a");
        assert!(archive.is_file(), "the build wrote no libhello_apple.a");
    }
}

/// The app `framebind create hello` writes into `folder` with `extra` arguments, and the
/// arguments that point its framework crates at this repository.
fn created_app(folder: &TempFolder, extra: &[&str]) -> (PathBuf, Vec<String>) {
    let mut create = Command::new(env!("CARGO_BIN_EXE_framebind"));
    create
        .args(["create", "hello", "--offline"])
        .args(extra)
        .current_dir(&folder.path)
        .env("PATH", "");
    succeed("framebind create", &mut create);
    let app = folder.path.join("hello");
    let manifest = std::fs::read_to_string(app.join("Cargo.toml")).expect("the workspace file");
    let patches = patch_arguments(&manifest);
    (app, patches)
}

/// The packages of cargo's unit graph `graph` that are built with `opt-level = "s"`, by name.
fn built_for_size(graph: &str) -> BTreeSet<&str> {
    graph
        .split("\"pkg_id\":\"")
        .skip(1)
        .filter(|unit| unit.contains("\"opt_level\":\"s\""))
        .filter_map(|unit| {
            // `<source>#<name>@<version>`, or `<folder>#<version>` for a folder of that name.
            let (folder, name) = unit.split('"').next()?.rsplit_once('#')?;
            name.split_once('@')
                .map(|(name, _)| name)
                .or_else(|| folder.rsplit('/').next())
        })
        .collect()
}

/// Cargo checks the crates a profile names against the whole dependency graph as it plans a build,
/// and warns about one that is not there. This plans the release build of a new app for each
/// platform alone and for all five and compiles nothing: `--unit-graph` prints the plan. It is an
/// unstable option, which `RUSTC_BOOTSTRAP` opens on the pinned toolchain.
#[test]
#[ignore = "resolves the third-party crates of every platform from the local registry"]
fn the_release_profile_names_only_the_apps_crates() {
    for platforms in [
        "android",
        "ios",
        "mac",
        "linux",
        "windows",
        "android,ios,mac,linux,windows",
    ] {
        let folder = TempFolder::new("template-profile");
        let target = folder.path.join("target");
        let (app, patches) = created_app(&folder, &["--platforms", platforms]);
        let mut lock = cargo_in(&app, &target);
        lock.args(["generate-lockfile", "--offline"]).args(&patches);
        succeed("cargo generate-lockfile", &mut lock);
        let plan = || {
            let mut plan = cargo_in(&app, &target);
            plan.env("RUSTC_BOOTSTRAP", "1")
                .args(["build", "--release", "--workspace", "--offline"])
                .args(["-Z", "unstable-options", "--unit-graph"])
                .args(&patches);
            let output = plan.output().expect("cargo starts");
            assert!(output.status.success(), "{}", error_tail(&output));
            (
                String::from_utf8(output.stdout).expect("a graph in UTF-8"),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            )
        };
        let (graph, messages) = plan();
        assert!(!messages.contains("warning"), "{platforms}: {messages}");
        let sized = built_for_size(&graph);
        for name in ["accesskit", "framebind-host", "framebind-widgets"] {
            assert!(sized.contains(name), "{platforms}: {name} in {sized:?}");
        }
        for name in ["hello", "framebind-core", "framebind-render"] {
            assert!(!sized.contains(name), "{platforms}: {name} in {sized:?}");
        }

        // The warning this test looks for does come for a crate the app has not.
        let manifest = app.join("Cargo.toml");
        let mut text = std::fs::read_to_string(&manifest).expect("the workspace file");
        text.push_str("\n[profile.release.package.framebind-motion]\nopt-level = \"s\"\n");
        std::fs::write(&manifest, text).expect("the workspace file is written");
        let (_, messages) = plan();
        assert!(
            messages.contains("warning") && messages.contains("framebind-motion"),
            "{platforms}: {messages}"
        );
    }
}

/// The value of `key` in the app's desktop settings.
fn desktop_setting(app: &Path, key: &str) -> String {
    std::fs::read_to_string(app.join("framebind-desktop.properties"))
        .expect("the desktop settings")
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(" = "))
        .unwrap_or_else(|| panic!("no {key} in the desktop settings"))
        .to_owned()
}

/// The desktop program of an app made with no `--platforms`, built with the title and the app id
/// its settings hold, which `app!` checks as it compiles. On Linux with a Wayland display its
/// check run presents a frame and ends by itself with exit 0; with no display it exits 4. On a
/// Mac it has no host and exits 5.
#[test]
#[ignore = "builds the framework: run with --ignored after a template change"]
fn the_desktop_program_builds_and_starts() {
    let folder = TempFolder::new("template-desktop");
    let target = framework_root().join("target/sdk-template-desktop");
    let _target_removed = RemovedOnDrop(target.clone());
    let (app, patches) = created_app(&folder, &["--name", "Hello App"]);

    let mut lock = cargo_in(&app, &target);
    lock.args(["generate-lockfile", "--offline"]).args(&patches);
    succeed("cargo generate-lockfile", &mut lock);

    let with_identity = || {
        let mut command = cargo_in(&app, &target);
        command
            .env(
                "FRAMEBIND_DESKTOP_TITLE",
                desktop_setting(&app, "desktop.title"),
            )
            .env(
                "FRAMEBIND_DESKTOP_APP_ID",
                desktop_setting(&app, "desktop.id"),
            );
        command
    };
    let mut build = with_identity();
    build
        .args(["build", "--offline", "-p"])
        .arg(desktop_setting(&app, "desktop.crate"))
        .args(&patches);
    succeed("cargo build of the desktop crate", &mut build);

    // The program and the views library have one name, so their documentation would too: the
    // manifest's `doc = false` leaves the program's out, and cargo warns of no collision.
    let mut doc = cargo_in(&app, &target);
    doc.args([
        "doc",
        "--offline",
        "--no-deps",
        "-p",
        "hello",
        "-p",
        "hello-desktop",
    ])
    .args(&patches);
    let documented = doc.output().expect("cargo doc starts");
    let messages = String::from_utf8_lossy(&documented.stderr);
    assert!(documented.status.success(), "{messages}");
    assert!(!messages.contains("collision"), "{messages}");

    let program = target
        .join("debug")
        .join(format!("hello{}", std::env::consts::EXE_SUFFIX));
    assert!(program.is_file(), "the build wrote no program named hello");
    // The workspace has one program to run.
    let run = until_at_rest(|| {
        with_identity()
            .args(["run", "--offline"])
            .args(&patches)
            .args(["--", "--check"])
            .output()
            .expect("cargo run starts")
    });
    let log = String::from_utf8_lossy(&run.stderr);
    println!("{log}");
    if cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some() {
        assert_eq!(run.status.code(), Some(0), "{log}");
        assert!(log.contains("presented="), "{log}");
        assert!(!log.contains("presented=0"), "{log}");
        assert!(log.contains(AT_REST), "{log}");
    } else if cfg!(target_os = "linux") {
        assert_eq!(run.status.code(), Some(4), "no display: {log}");
    } else if cfg!(target_os = "macos") {
        assert_eq!(run.status.code(), Some(5), "no desktop host: {log}");
    }
}

/// The check run's line for an app that drew nothing and took no CPU time while it rested.
const AT_REST: &str = "rest_frames=0 rest_cpu_ticks=0";

/// The check run `run` makes, up to three times while it says that a frame-free rest took CPU
/// time. A machine that others share books a tick to a program that did nothing now and then; the
/// noise only adds, so a program that does not rest fails each time. Frames at rest are no noise.
fn until_at_rest(mut run: impl FnMut() -> std::process::Output) -> std::process::Output {
    let mut last = run();
    for _ in 0..2 {
        let log = String::from_utf8_lossy(&last.stderr).into_owned();
        if !log.contains("rest_frames=0 ") || log.contains(AT_REST) {
            break;
        }
        println!("once more: {log}");
        last = run();
    }
    last
}

/// Whether the file at `path` holds `text`.
#[cfg(target_os = "linux")]
fn holds(path: &Path, text: &str) -> bool {
    let bytes = std::fs::read(path).expect("the program");
    bytes
        .windows(text.len())
        .any(|window| window == text.as_bytes())
}

/// The check run of the program at `path`, started by hand.
#[cfg(target_os = "linux")]
fn assert_check_passes(path: &Path) {
    let run = until_at_rest(|| Command::new(path).arg("--check").output().expect("starts"));
    let log = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{log}");
    assert!(log.contains(AT_REST), "{log}");
}

/// Points cargo at this repository's crates through a `.cargo/config.toml` above the app, so the tool
/// runs as a developer runs it.
#[cfg(any(target_os = "linux", windows))]
fn take_crates_from_here(folder: &TempFolder, patches: &[String]) {
    let settings: String = patches
        .iter()
        .filter(|word| *word != "--config")
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::create_dir(folder.path.join(".cargo")).expect("the folder");
    let config = format!("net.offline = true\n{settings}");
    std::fs::write(folder.path.join(".cargo/config.toml"), config).expect("the file");
}

/// `framebind` with `words` in `app`, which must succeed: its two outputs.
#[cfg(any(target_os = "linux", windows))]
fn framebind(app: &Path, target: &Path, words: &[&str]) -> (String, String) {
    let output = until_at_rest(|| {
        Command::new(env!("CARGO_BIN_EXE_framebind"))
            .args(words)
            .current_dir(app)
            .env("CARGO_TARGET_DIR", target)
            .env("CARGO_INCREMENTAL", "0")
            .output()
            .expect("the framebind binary runs")
    });
    let printed = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{words:?}\n{printed}{}",
        error_tail(&output)
    );
    println!("framebind {}\n{printed}", words.join(" "));
    (
        printed,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// `framebind build linux`, `build linux release` and `run linux --check` of an app from `framebind
/// create`, on a Wayland display.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "builds the framework twice and needs a Wayland display"]
fn the_linux_build_ships_and_runs() {
    let folder = TempFolder::new("template-linux");
    let target = framework_root().join("target/sdk-template-linux");
    let _target_removed = RemovedOnDrop(target.clone());
    let (app, patches) = created_app(&folder, &["--name", "Hello App"]);
    take_crates_from_here(&folder, &patches);
    let framebind = |words: &[&str]| framebind(&app, &target, words);
    framebind(&["build", "linux"]);
    let (printed, messages) = framebind(&["build", "linux", "release"]);
    assert!(!messages.contains("holds a path"), "{messages}");
    let out = app.join("target/desktop/linux");

    // A debug program names the folders it was built from, so the search finds what it looks for; a
    // release program names none of them.
    let framework = framework_root();
    let framework = framework.to_str().expect("UTF-8");
    assert!(holds(&out.join("debug/hello"), framework));
    let release = out.join("release/hello");
    assert!(!holds(&release, framework), "the framework's folder");
    let app_folder = app.canonicalize().expect("the app");
    assert!(!holds(&release, app_folder.to_str().expect("UTF-8")));
    for name in ["HOME", "CARGO_HOME"] {
        let folder = std::env::var(name).unwrap_or_default();
        assert!(
            folder.len() < 2 || !holds(&release, &format!("{folder}/")),
            "{name}"
        );
    }

    let entry = out.join("release/share/applications/com.example.hello.desktop");
    if let Ok(checked) = Command::new("desktop-file-validate").arg(&entry).output() {
        assert!(checked.status.success(), "desktop-file-validate");
        println!("desktop-file-validate: passed");
    }
    let (_, log) = framebind(&["run", "linux", "--check"]);
    println!("{log}");

    let archive = printed
        .lines()
        .find_map(|line| line.strip_prefix("ARCHIVE: "))
        .expect("an archive");
    println!(
        "archive: {} bytes",
        std::fs::metadata(archive).expect("the archive").len()
    );
    let unpacked = folder.path.join("unpacked");
    std::fs::create_dir(&unpacked).expect("the folder");
    let mut tar = Command::new("tar");
    tar.args(["-xzf", archive]).current_dir(&unpacked);
    succeed("tar", &mut tar);
    let name = Path::new(archive)
        .file_name()
        .and_then(|name| name.to_str());
    let name = name.and_then(|name| name.strip_suffix(".tar.gz"));
    let unpacked = unpacked.join(name.expect("a name"));
    let entry = unpacked.join("share/applications/com.example.hello.desktop");
    let entry = std::fs::read_to_string(entry).expect("the entry");
    assert!(entry.contains("\nExec=hello\n"), "{entry}");
    assert!(!entry.contains('/'), "a path of this machine: {entry}");
    assert!(printed.contains("\nglibc: 2."), "{printed}");
    assert_check_passes(&unpacked.join("hello"));
}

/// How the program at `path` ends when it is started with `--check`: its exit code; none when Windows
/// shows a box about it instead of starting it, and nobody closes the box for 30 s.
#[cfg(windows)]
fn check_code(path: &Path) -> Option<i32> {
    use std::time::{Duration, Instant};

    let mut run = Command::new(path).arg("--check").spawn().ok()?;
    let end = Instant::now() + Duration::from_secs(30);
    while Instant::now() < end {
        if let Some(status) = run.try_wait().expect("the program is waited for") {
            return status.code();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(run.kill());
    drop(run.wait());
    None
}

/// `framebind build windows`, `build windows release`, `--allow-screenshots` and `run windows --check`
/// of an app from `framebind create`. Then a file that is no DLL is put beside the program under the
/// names of DLLs it imports and Windows does not hold ready for every process: the program starts all
/// the same. The same program linked without the load flag does not start, which shows that the file is
/// one Windows would take.
///
/// On a machine with no Vulkan driver the program ends with 3, and the check run is left out.
#[cfg(windows)]
#[test]
#[ignore = "builds the framework twice, and needs Microsoft's C++ build tools"]
fn the_windows_build_ships_and_runs() {
    const PLANTED: [&str; 3] = ["dwrite.dll", "dwmapi.dll", "wtsapi32.dll"];
    let folder = TempFolder::new("template-windows");
    let target = framework_root().join("target/sdk-template-windows");
    let _target_removed = RemovedOnDrop(target.clone());
    let (app, patches) = created_app(&folder, &["--name", "Hello App"]);
    take_crates_from_here(&folder, &patches);
    framebind(&app, &target, &["build", "windows", "--allow-screenshots"]);
    framebind(&app, &target, &["build", "windows"]);
    let (printed, messages) = framebind(&app, &target, &["build", "windows", "release"]);
    assert!(!messages.contains("holds a path"), "{messages}");
    let archive = printed
        .lines()
        .find_map(|line| line.strip_prefix("ARCHIVE: "))
        .expect("an archive");
    let tar = r"C:\Windows\System32\tar.exe";
    let listed = Command::new(tar).args(["-tf", archive]).output();
    let listed = String::from_utf8(listed.expect("tar.exe starts").stdout).expect("UTF-8");
    println!("{listed}");
    assert_eq!(listed.lines().count(), 2, "the folder and the program");

    let release = app.join(r"target\desktop\windows\release\hello.exe");
    let code = check_code(&release);
    assert!(matches!(code, Some(0 | 3)), "{code:?}");
    if code == Some(0) {
        for words in [
            &["run", "windows", "--check"][..],
            &["run", "windows", "release", "--check"],
        ] {
            let (_, log) = framebind(&app, &target, words);
            println!("{log}");
        }
    }

    let planted = folder.path.join("planted");
    std::fs::create_dir(&planted).expect("the folder");
    for name in PLANTED {
        std::fs::write(planted.join(name), b"no DLL").expect("the file");
    }
    let program = planted.join("hello.exe");
    std::fs::copy(&release, &program).expect("the program is copied");
    assert_eq!(check_code(&program), code, "a planted DLL was looked at");

    // The recorded break: no flag, and the planted file stops the program.
    let script = app.join(r"crates\hello-desktop\build.rs");
    let text = std::fs::read_to_string(&script).expect("the build script");
    let without = text.replace("/DEPENDENTLOADFLAG:0x800", "/DEPENDENTLOADFLAG:0");
    assert_ne!(text, without);
    std::fs::write(&script, without).expect("the build script is written");
    let mut build = cargo_in(&app, &target);
    build.args(["build", "--offline", "--release", "-p", "hello-desktop"]);
    succeed("cargo build without the flag", &mut build);
    std::fs::remove_file(&program).expect("the program goes");
    std::fs::copy(target.join(r"release\hello.exe"), &program).expect("the program is copied");
    let code = check_code(&program);
    assert!(!matches!(code, Some(0..=101)), "it started: {code:?}");
}

/// Runs the compiled build script `program` as cargo runs it for `target_os` and `target_env`,
/// with `resources` as the tool's variable.
fn run_build_script(
    program: &Path,
    (target_os, target_env): (&str, &str),
    resources: Option<&std::ffi::OsStr>,
) -> Output {
    let crate_folder = program
        .parent()
        .expect("a parent")
        .join("hello/crates/hello-desktop");
    let mut command = Command::new(program);
    command
        .env("CARGO_CFG_TARGET_OS", target_os)
        .env("CARGO_CFG_TARGET_ENV", target_env)
        .env("CARGO_MANIFEST_DIR", &crate_folder)
        .current_dir(&crate_folder)
        .env_remove("FRAMEBIND_WINDOWS_RESOURCES");
    if let Some(resources) = resources {
        command.env("FRAMEBIND_WINDOWS_RESOURCES", resources);
    }
    command.output().expect("the build script starts")
}

/// The build script of the Windows half, compiled alone (it uses the standard library only).
#[test]
fn the_build_script_checks_the_resource_file() {
    let folder = TempFolder::new("template-build-script");
    let (app, _) = created_app(&folder, &["--platforms", "windows"]);
    let program = folder
        .path
        .join(format!("script{}", std::env::consts::EXE_SUFFIX));
    let rustc = cargo().with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX));
    let mut compile = Command::new(rustc);
    compile
        .args(["--edition", "2024", "-D", "warnings", "-o"])
        .arg(&program)
        .arg(app.join("crates/hello-desktop/build.rs"));
    succeed("rustc of the build script", &mut compile);

    let always = "cargo:rerun-if-changed=build.rs\n\
                  cargo:rerun-if-env-changed=FRAMEBIND_WINDOWS_RESOURCES\n";
    let flag = "cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800\n";
    let msvc = ("windows", "msvc");
    let printed = |platform, resources: Option<&Path>| {
        let output = run_build_script(&program, platform, resources.map(Path::as_os_str));
        assert!(output.status.success(), "{}", error_tail(&output));
        String::from_utf8(output.stdout)
            .expect("UTF-8")
            .replace('\r', "")
    };
    assert_eq!(printed(("linux", "gnu"), None), always);
    // The GNU toolchain takes neither protection: the build says so, and goes on.
    let gnu = printed(("windows", "gnu"), None);
    let warning = gnu
        .strip_prefix(always)
        .and_then(|rest| rest.strip_prefix("cargo:warning="))
        .unwrap_or_else(|| panic!("no warning in {gnu}"));
    assert_eq!(warning.lines().count(), 1, "{warning}");
    for part in ["C runtime", "DLL", "rustup set default-host"] {
        assert!(warning.contains(part), "{part} in {warning}");
    }
    assert_eq!(printed(msvc, None), format!("{always}{flag}"));
    assert_eq!(
        printed(msvc, Some(Path::new(""))),
        format!("{always}{flag}")
    );

    let inside = app.join("target/desktop/hello.res");
    std::fs::create_dir_all(inside.parent().expect("a parent")).expect("the folder");
    std::fs::write(&inside, b"resources").expect("the file");
    let file = inside.to_str().expect("UTF-8");
    assert_eq!(
        printed(msvc, Some(&inside)),
        format!("{always}{flag}cargo:rerun-if-changed={file}\ncargo:rustc-link-arg-bins={file}\n")
    );

    // Each of these stops the build, and no line of the script holds the path given.
    let outside = folder.path.join("secret.res");
    std::fs::write(&outside, b"resources").expect("the file");
    let climbing = app.join("target/../../secret.res");
    let missing = app.join("target/secret.res");
    let relative = PathBuf::from("../../target/desktop/hello.res");
    let refused = vec![outside, climbing, missing, relative];
    #[cfg(unix)]
    let refused = {
        let link = app.join("target/secret-link.res");
        std::os::unix::fs::symlink(folder.path.join("secret.res"), &link).expect("a link");
        // A line break would start a line of the script's own for cargo to read.
        let broken = app.join("target/secret\ncargo:rustc-link-arg=x.res");
        std::fs::write(&broken, b"resources").expect("the file");
        [refused, vec![link, broken]].concat()
    };
    for path in refused {
        let output = run_build_script(&program, msvc, Some(path.as_os_str()));
        assert!(!output.status.success(), "{} is taken", path.display());
        let printed = String::from_utf8_lossy(&output.stdout).replace('\r', "");
        assert_eq!(printed, format!("{always}{flag}"), "{}", path.display());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("FRAMEBIND_WINDOWS_RESOURCES"), "{error}");
        assert!(!error.contains("secret"), "{error}");
    }
}
