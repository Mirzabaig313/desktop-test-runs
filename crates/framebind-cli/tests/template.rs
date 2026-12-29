//! Builds the apps `framebind create` writes, against the crates of this repository.
//!
//! Most tests are ignored, since a cold build takes minutes. Run them after a change to the
//! template: `cargo test -p framebind-cli --test template -- --ignored`.
//!
//! They work offline. Crates come from the local registry cache, and the framework's own are
//! patched in with `--config` arguments, since a `[patch]` in the app would change what is tested.
//! Runs share the folders `target/sdk-template*`, so start only one at a time.

mod support;
#[cfg(windows)]
mod throwaway_certificate;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use support::TempFolder;

/// How much of a failed step's output is shown.
const ERROR_TAIL_LINES: usize = 40;

fn framework_root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the framework's folder exists");
    // Some tools do not take the long form, `\\?\C:\...`.
    let plain = root.to_str().and_then(|text| text.strip_prefix(r"\\?\"));
    plain.map_or(root.clone(), PathBuf::from)
}

struct RemovedOnDrop(PathBuf);

impl Drop for RemovedOnDrop {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

fn toml_string(path: &Path) -> String {
    let text = path.to_str().expect("the path is UTF-8");
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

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

/// The framework crates in `[workspace.dependencies]`.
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

/// `ANDROID_NDK_HOME`, else the pinned version in the SDK.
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

fn error_tail(output: &Output) -> String {
    let error = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = error.lines().collect();
    lines[lines.len().saturating_sub(ERROR_TAIL_LINES)..].join("\n")
}

/// `CARGO` is set in a test run.
fn cargo() -> PathBuf {
    std::env::var_os("CARGO").map_or_else(|| PathBuf::from("cargo"), PathBuf::from)
}

/// No download, no toolchain installation and no compiler flags from the environment.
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

/// Returns the app and the arguments that patch the framework crates in.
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

/// The packages of a unit graph with `opt-level = "s"`.
fn built_for_size(graph: &str) -> BTreeSet<&str> {
    graph
        .split("\"pkg_id\":\"")
        .skip(1)
        .filter(|unit| unit.contains("\"opt_level\":\"s\""))
        .filter_map(|unit| {
            // `<source>#<name>@<version>`, or `<folder>#<version>`.
            let (folder, name) = unit.split('"').next()?.rsplit_once('#')?;
            name.split_once('@')
                .map(|(name, _)| name)
                .or_else(|| folder.rsplit('/').next())
        })
        .collect()
}

/// cargo warns about a profile for a crate that is not in the graph. `--unit-graph` plans the build
/// without compiling. It is unstable, so `RUSTC_BOOTSTRAP` turns it on.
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

        // The warning does appear for a crate the app lacks.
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

fn desktop_setting(app: &Path, key: &str) -> String {
    std::fs::read_to_string(app.join("framebind-desktop.properties"))
        .expect("the desktop settings")
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(" = "))
        .unwrap_or_else(|| panic!("no {key} in the desktop settings"))
        .to_owned()
}

/// With a Wayland display the check run succeeds. Without one the app exits with 4, and on a Mac,
/// which has no desktop host, with 5.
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

    // The program and the views library have the same name. `doc = false` avoids a collision.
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

const AT_REST: &str = "rest_frames=0 rest_cpu_ticks=0";

/// Tries up to three times while only CPU ticks at rest fail. On a shared machine a tick can be
/// charged to a program that did nothing.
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

#[cfg(any(target_os = "linux", windows))]
const ASSET: &[u8] = b"a beach";

#[cfg(any(target_os = "linux", windows))]
fn add_asset(path: &Path) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("the assets folder");
    std::fs::write(path, ASSET).expect("the asset");
}

#[cfg(target_os = "linux")]
fn holds(path: &Path, text: &str) -> bool {
    let bytes = std::fs::read(path).expect("the program");
    bytes
        .windows(text.len())
        .any(|window| window == text.as_bytes())
}

#[cfg(target_os = "linux")]
fn assert_check_passes(path: &Path) {
    let run = until_at_rest(|| Command::new(path).arg("--check").output().expect("starts"));
    let log = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{log}");
    assert!(log.contains(AT_REST), "{log}");
}

/// A `.cargo/config.toml` above the app, so the tool itself runs without extra arguments.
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

#[cfg(any(target_os = "linux", windows))]
fn framebind_command(app: &Path, target: &Path, words: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_framebind"));
    command
        .args(words)
        .current_dir(app)
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_INCREMENTAL", "0");
    command
}

#[cfg(any(target_os = "linux", windows))]
fn framebind(app: &Path, target: &Path, words: &[&str]) -> (String, String) {
    let output = until_at_rest(|| {
        framebind_command(app, target, words)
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

#[cfg(target_os = "linux")]
#[test]
#[ignore = "builds the framework twice and needs a Wayland display"]
fn the_linux_build_ships_and_runs() {
    let folder = TempFolder::new("template-linux");
    let target = framework_root().join("target/sdk-template-linux");
    let _target_removed = RemovedOnDrop(target.clone());
    let (app, patches) = created_app(&folder, &["--name", "Hello App"]);
    let asset = "assets/images/beach.jpg";
    add_asset(&app.join(asset));
    take_crates_from_here(&folder, &patches);
    let framebind = |words: &[&str]| framebind(&app, &target, words);
    framebind(&["build", "linux"]);
    let (printed, messages) = framebind(&["build", "linux", "release"]);
    assert!(!messages.contains("holds a path"), "{messages}");
    let out = app.join("target/desktop/linux");

    // A debug program holds paths, which shows that the search works.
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
    assert_eq!(std::fs::read(unpacked.join(asset)).ok(), Some(ASSET.into()));
    assert_check_passes(&unpacked.join("hello"));

    signs_with_a_throwaway_key(&folder, &app, &target);
    framebind(&["build", "linux", "release"]);
    assert!(!Path::new(&format!("{archive}.asc")).exists(), "stale");
}

/// A GnuPG home of the test's own. Its programs end when this drops.
#[cfg(target_os = "linux")]
struct GnupgHome(PathBuf);

#[cfg(target_os = "linux")]
impl GnupgHome {
    fn run(&self, words: &[&str]) -> Output {
        let mut gpg = Command::new("gpg");
        gpg.env("GNUPGHOME", &self.0).args(words);
        gpg.output().expect("gpg starts")
    }
}

#[cfg(target_os = "linux")]
impl Drop for GnupgHome {
    fn drop(&mut self) {
        let mut stop = Command::new("gpgconf");
        stop.env("GNUPGHOME", &self.0).args(["--kill", "all"]);
        drop(stop.output());
    }
}

#[cfg(target_os = "linux")]
impl GnupgHome {
    fn make_key(&self, user: &str) {
        let made = self.run(&[
            "--batch",
            "--passphrase",
            "",
            "--quick-generate-key",
            user,
            "ed25519",
            "sign",
            "1d",
        ]);
        assert!(made.status.success(), "{}", error_tail(&made));
    }

    /// The fingerprint in the first line of `words`' output that starts with `start`.
    fn fingerprint(&self, words: &[&str], start: &str, separator: char, field: usize) -> String {
        let output = self.run(words);
        assert!(output.status.success(), "{}", error_tail(&output));
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let mut lines = text.lines();
        let line = lines.find(|line| line.starts_with(start)).expect(start);
        line.split(separator).nth(field).expect(start).to_owned()
    }
}

/// `build linux release --sign` with a real `gpg`. Left out, with a line, where there is none.
#[cfg(target_os = "linux")]
fn signs_with_a_throwaway_key(folder: &TempFolder, app: &Path, target: &Path) {
    use std::os::unix::fs::DirBuilderExt;

    if Command::new("gpg").arg("--version").output().is_err() {
        println!("gpg is not on this machine: --sign was NOT tried");
        return;
    }
    let home = folder.path.join("gnupg");
    let mut private = std::fs::DirBuilder::new();
    private.mode(0o700).create(&home).expect("the folder");
    let home = GnupgHome(home);
    let signed = |name: &str| {
        let words = ["-v", "build", "linux", "release", "--sign", name];
        let mut build = framebind_command(app, target, &words);
        let output = build.env("GNUPGHOME", &home.0).output();
        let output = output.expect("the framebind binary runs");
        let printed = String::from_utf8_lossy(&output.stdout).into_owned();
        let messages = String::from_utf8_lossy(&output.stderr).into_owned();
        let shown = format!("{printed}{messages}").to_lowercase();
        assert!(
            !shown.contains("throwaway") && !shown.contains("example.com"),
            "{shown}"
        );
        (output.status.code(), printed, messages)
    };

    // `gpg` alone takes this key for bob's: the address is a part of its own.
    home.make_key("Throwaway Notbob <notbob@example.com>");
    let (ended, _, messages) = signed("bob@example.com");
    assert_eq!(ended, Some(2), "{messages}");
    assert!(messages.contains("no key of yours"), "{messages}");

    home.make_key("Throwaway Bob <bob@example.com>");
    let list = [
        "--batch",
        "--with-colons",
        "--list-secret-keys",
        "<bob@example.com>",
    ];
    let bob = home.fingerprint(&list, "fpr:", ':', 9);
    let (ended, printed, messages) = signed("bob@example.com");
    assert_eq!(ended, Some(0), "{printed}{messages}");
    assert!(printed.contains("\nok signature\n"), "{printed}");
    let place = |word: &str| {
        let mut lines = printed.lines();
        lines
            .find_map(|line| line.strip_prefix(word))
            .expect("the line")
    };
    let (archive, signature) = (place("ARCHIVE: "), place("SIGNATURE: "));
    assert_eq!(signature, format!("{archive}.asc"));
    let verify = ["--status-fd", "1", "--verify", signature, archive];
    let signer = home.fingerprint(&verify, "[GNUPG:] VALIDSIG ", ' ', 2);
    assert_eq!(signer, bob, "signed by bob's key");
    println!("gpg --verify: passed, bob's key\n{printed}");

    let before = std::fs::read(archive).expect("the archive");
    for (name, sentence) in [
        ("Throwaway", "more than one of your keys fits --sign"),
        ("nobody@example.com", "no key of yours"),
    ] {
        let (ended, _, messages) = signed(name);
        assert_eq!(ended, Some(2), "{messages}");
        assert!(messages.contains(sentence), "{messages}");
    }
    assert!(std::fs::read(archive).expect("the archive") == before);
    assert!(Path::new(signature).exists(), "the last build stays");
}

/// `None` when Windows shows an error box instead of starting the program.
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

/// Builds, starts and checks an app on Windows.
///
/// A file that is no DLL is then put beside the program under the names of its imports. The program
/// must still start. Linked without the load flag it must not, which shows that Windows would have
/// taken the file. Without a Vulkan driver the check run is left out.
#[cfg(windows)]
#[test]
#[ignore = "builds the framework twice, and needs Microsoft's C++ build tools"]
fn the_windows_build_ships_and_runs() {
    const PLANTED: [&str; 3] = ["dwrite.dll", "dwmapi.dll", "wtsapi32.dll"];
    let folder = TempFolder::new("template-windows");
    let target = framework_root().join("target/sdk-template-windows");
    let _target_removed = RemovedOnDrop(target.clone());
    let (app, patches) = created_app(&folder, &["--name", "Hello App"]);
    add_asset(&app.join("assets/images/beach.jpg"));
    take_crates_from_here(&folder, &patches);
    framebind(&app, &target, &["build", "windows", "--allow-screenshots"]);
    let (_, debug_messages) = framebind(&app, &target, &["build", "windows"]);
    let (printed, messages) = framebind(&app, &target, &["build", "windows", "release"]);
    assert!(!messages.contains("holds a path"), "{messages}");
    // `WINDOWS_SYSTEM_DLLS` holds every import of a new app.
    for messages in [&debug_messages, &messages] {
        assert!(!messages.contains("the program needs"), "{messages}");
    }
    let archive = printed
        .lines()
        .find_map(|line| line.strip_prefix("ARCHIVE: "))
        .expect("an archive");
    let tar = r"C:\Windows\System32\tar.exe";
    let listed = Command::new(tar).args(["-tf", archive]).output();
    let listed = String::from_utf8(listed.expect("tar.exe starts").stdout).expect("UTF-8");
    println!("{listed}");
    assert!(listed.contains("/assets/images/beach.jpg"));
    assert_eq!(
        listed.lines().count(),
        5,
        "the program, the asset and three folders"
    );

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

    signs_with_a_throwaway_certificate(&folder, &app, &target, code);

    // Without the flag the planted file stops the program.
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

/// `build windows release --sign` with a certificate of its own. It changes the certificate stores
/// of the machine, so it runs on a throwaway machine only, and else says that it was left out.
#[cfg(windows)]
fn signs_with_a_throwaway_certificate(
    folder: &TempFolder,
    app: &Path,
    target: &Path,
    code: Option<i32>,
) {
    use throwaway_certificate::{Certificate, NAME, Trusted, is_throwaway_machine};

    if !is_throwaway_machine() {
        println!("not marked as a throwaway machine: --sign was NOT tried");
        return;
    }
    let release = |name: &str| {
        let words = ["-v", "build", "windows", "release", "--sign", name];
        let output = framebind_command(app, target, &words).output();
        let output = output.expect("the framebind binary runs");
        let printed = String::from_utf8_lossy(&output.stdout).into_owned();
        let messages = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(!printed.contains(name), "{printed}");
        assert!(!messages.contains(name), "{messages}");
        (output.status.code(), printed, messages)
    };
    let certificate = Certificate::new();
    let (ended, printed, messages) = release(NAME);
    assert_eq!(ended, Some(1), "not trusted: {printed}{messages}");
    assert!(messages.contains("does not trust"), "{messages}");
    println!("an untrusted certificate stopped the build");

    let trusted = Trusted::new(&certificate, &folder.path);
    for name in [certificate.thumbprint(), NAME] {
        let (ended, printed, messages) = release(name);
        assert_eq!(ended, Some(0), "{printed}{messages}");
        assert!(printed.contains("ok signature"), "{printed}");
        let archive = printed
            .lines()
            .find_map(|line| line.strip_prefix("ARCHIVE: "))
            .expect("an archive");
        let signtool = messages
            .lines()
            .find_map(|line| line.split_once(" verify /pa "))
            .expect("the check's own line")
            .0;
        let unpacked = folder.path.join(if name == NAME { "name" } else { "hash" });
        std::fs::create_dir(&unpacked).expect("the folder");
        let mut tar = Command::new(r"C:\Windows\System32\tar.exe");
        tar.args(["-xf", archive]).current_dir(&unpacked);
        succeed("tar", &mut tar);
        let inside = Path::new(archive).file_stem().expect("a name");
        let program = unpacked.join(inside).join("hello.exe");
        let mut verify = Command::new(signtool);
        verify.args(["verify", "/pa"]).arg(&program);
        succeed("signtool verify", &mut verify);
        assert_eq!(check_code(&program), code, "the signed program starts");
        println!("signed, packed, verified and started\n{printed}");
    }
    drop(trusted);
    drop(certificate);
}

/// Runs the build script as cargo does. `resources` is the tool's variable.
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
    // The GNU toolchain has neither protection. The script says so and goes on.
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

    // Each of these stops the build without printing the path.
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
        // cargo would read what follows the line break as a line of its own.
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
