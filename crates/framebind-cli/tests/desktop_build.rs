//! The real binary's Linux build and run, with stubs of cargo and rustc and the machine's own tar.
//! The built program is `framebind` itself.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

mod stubs;
mod support;

use stubs::{output_of, start, stub, write};
use support::TempFolder;

const SETTINGS: &str = "desktop.platforms = linux\ndesktop.crate = hello-desktop\n\
                        desktop.title = Hello App\ndesktop.id = com.example.hello\n";

fn app(folder: &TempFolder, program: &Path) -> PathBuf {
    let root = folder.path.canonicalize().expect("the folder");
    let app = root.join("hello");
    for (file, text) in [
        ("framebind-desktop.properties", SETTINGS),
        ("Cargo.toml", "[workspace]\n"),
        ("Cargo.lock", "version = 4\n"),
        ("crates/hello-desktop/Cargo.toml", "[package]\n"),
        ("crates/hello-desktop/icon.svg", "<svg/>\n"),
    ] {
        write(&app.join(file), text);
    }
    let built = root.join("built/hello");
    write(&built, "");
    fs::copy(program, &built).expect("the program is copied");
    let (built, shown) = (built.display(), app.display());
    let version = env!("CARGO_PKG_VERSION");
    stub(
        &root.join("bin/cargo"),
        &format!(
            r#"case "$1" in
fetch) exit 0 ;;
pkgid) echo "path+file:///x/framebind-desktop#{version}" ;;
build) echo '{{"reason":"compiler-artifact","package_id":"path+file://{shown}/crates/hello-desktop#0.3.0","manifest_path":"{shown}/crates/hello-desktop/Cargo.toml","target":{{"kind":["bin"],"crate_types":["bin"],"name":"hello"}},"filenames":["{built}"],"executable":"{built}","fresh":false}}' ;;
*) exit 1 ;;
esac"#
        ),
    );
    let triple = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
    stub(&root.join("bin/rustc"), &format!("echo 'host: {triple}'"));
    app
}

/// With a umask that shuts other users out.
fn command(app: &Path, words: &[&str]) -> Command {
    let root = app.parent().expect("a parent");
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", "umask 077; exec \"$0\" \"$@\""])
        .arg(env!("CARGO_BIN_EXE_framebind"))
        .args(words)
        .current_dir(app)
        .env_clear()
        .env("HOME", root.join("nobody"))
        .env("PATH", format!("{}/bin:/usr/bin:/bin", root.display()))
        .stdin(Stdio::null());
    command
}

fn framebind(app: &Path, words: &[&str]) -> Output {
    output_of(&mut command(app, words))
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).expect("the folder");
    let mut names: Vec<String> = entries
        .map(|entry| entry.expect("an entry").file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    names.sort_unstable();
    names
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn mode(path: &Path) -> u32 {
    let found = path.metadata();
    found.expect("the file is there").permissions().mode() & 0o7777
}

fn own_binary() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_framebind"))
}

#[test]
fn a_release_ships_a_folder_and_an_archive() {
    let folder = TempFolder::new("linux-build");
    let app = app(&folder, own_binary());
    let asset = "assets/images/beach.jpg";
    write(&app.join(asset), "a beach");
    let output = framebind(&app, &["build", "linux", "release"]);
    let printed = text(&output.stdout);
    let error = text(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{printed}{error}");
    let out = app.join("target/desktop/linux");
    let name = format!("hello-0.3.0-linux-{}", std::env::consts::ARCH);
    let archive = out.join(format!("{name}.tar.gz"));
    assert!(printed.ends_with(&format!("ARCHIVE: {}\n", archive.display())));

    let unpacked = folder.path.join("unpacked");
    fs::create_dir(&unpacked).expect("a folder");
    let tar = |words: &[&str]| {
        let mut command = Command::new("tar");
        command.args(words).arg(&archive).current_dir(&unpacked);
        let output = output_of(&mut command);
        assert!(output.status.success(), "{}", text(&output.stderr));
        text(&output.stdout)
    };
    let listing = tar(&["--numeric-owner", "-tvzf"]);
    for line in listing.lines() {
        assert!(line.contains(" 0/0 "), "the builder's number: {line}");
        assert!(line.contains(&format!(" {name}/")), "the folder: {line}");
    }
    let listing = tar(&["-tzf"]);
    let packed: Vec<&str> = listing.lines().map(|line| &line[name.len()..]).collect();
    assert_eq!(
        packed[..6],
        [
            "/",
            "/assets/",
            "/assets/images/",
            "/assets/images/beach.jpg",
            "/hello",
            "/share/"
        ],
        "sorted by name"
    );
    tar(&["-xpzf"]);
    let entry = "share/applications/com.example.hello.desktop";
    let icon = "share/icons/hicolor/scalable/apps/com.example.hello.svg";
    for root in [out.join("release"), unpacked.join(&name)] {
        for (file, bits) in [
            ("", 0o755),
            ("hello", 0o755),
            ("share", 0o755),
            ("share/applications", 0o755),
            ("share/icons/hicolor/scalable/apps", 0o755),
            (entry, 0o644),
            (icon, 0o644),
            ("assets", 0o755),
            ("assets/images", 0o755),
            (asset, 0o644),
        ] {
            assert_eq!(mode(&root.join(file)), bits, "{file}");
        }
        let shipped = fs::read(root.join("hello")).expect("the program");
        assert!(shipped == fs::read(own_binary()).expect("the binary"));
    }
}

#[test]
fn a_linked_asset_exits_2_and_is_named() {
    let folder = TempFolder::new("linux-linked-asset");
    let app = app(&folder, own_binary());
    fs::create_dir(app.join("assets")).expect("a folder");
    std::os::unix::fs::symlink("/etc/hostname", app.join("assets/a.png")).expect("a link");
    let output = framebind(&app, &["build", "linux"]);
    assert_eq!(output.status.code(), Some(2));
    let error = text(&output.stderr);
    assert!(
        error.starts_with("assets/a.png is a symbolic link"),
        "{error}"
    );
}

#[test]
fn a_program_that_is_no_binary_exits_1() {
    let folder = TempFolder::new("linux-no-binary");
    let script = folder.path.join("script");
    stub(
        &script,
        &format!("exit 0 # {}", "longer than an ELF header ".repeat(4)),
    );
    let app = app(&folder, &script);
    let output = framebind(&app, &["build", "linux"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("not an ELF file"));
    assert!(!app.join("target/desktop/linux/debug").exists());
}

#[test]
fn a_wrong_setup_exits_2_and_a_wrong_option_64() {
    let folder = TempFolder::new("linux-setup");
    let app = app(&folder, own_binary());
    let output = framebind(&app, &["build", "linux", "--exec", "bin/hello"]);
    assert_eq!(output.status.code(), Some(64));
    write(
        &app.join("framebind-desktop.properties"),
        &SETTINGS.replace("= linux", "= windows"),
    );
    let output = framebind(&app, &["build", "linux"]);
    assert_eq!(output.status.code(), Some(2));
}

/// `framebind` exits with 64 when it gets no command.
#[test]
fn a_run_starts_the_program_and_reads_its_code() {
    let folder = TempFolder::new("linux-run");
    let app = app(&folder, own_binary());
    let output = framebind(&app, &["run", "linux"]);
    let error = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{error}");
    assert!(
        error.contains("no command given\n"),
        "its own line: {error}"
    );
    assert!(
        error.ends_with("the app ended with exit code 64\n"),
        "{error}"
    );
}

/// Two builds at once: both succeed, and one whole result is left.
#[test]
fn two_builds_at_once_both_succeed() {
    let folder = TempFolder::new("linux-pairs");
    let app = app(&folder, own_binary());
    let out = app.join("target/desktop/linux");
    let archive = format!("hello-0.3.0-linux-{}.tar.gz", std::env::consts::ARCH);
    for pair in 0..40 {
        let start_build = || {
            let mut build = command(&app, &["build", "linux", "release"]);
            start(build.stdout(Stdio::piped()).stderr(Stdio::piped()))
        };
        let first = start_build();
        std::thread::sleep(Duration::from_millis(pair * 90 / 39));
        let second = start_build();
        for build in [first, second] {
            let output = build.wait_with_output().expect("it ends");
            let error = text(&output.stderr);
            assert_eq!(output.status.code(), Some(0), "pair {pair}: {error}");
        }
        assert_eq!(names(&out), [archive.as_str(), "release"], "pair {pair}");
        assert_eq!(names(&out.join("release")), ["hello", "share"]);
        let listed = output_of(Command::new("tar").arg("-tzf").arg(out.join(&archive)));
        assert!(listed.status.success(), "pair {pair}");
        assert_eq!(text(&listed.stdout).lines().count(), 10, "pair {pair}");
    }
}

#[test]
fn a_closed_pipe_leaves_a_whole_build() {
    let folder = TempFolder::new("linux-pipe");
    let app = app(&folder, own_binary());
    let mut build = command(&app, &["build", "linux", "release"]);
    let mut build = start(build.stdout(Stdio::piped()));
    drop(build.stdout.take());
    assert_eq!(build.wait().expect("it ends").code(), Some(0));
    let out = app.join("target/desktop/linux");
    assert_eq!(names(&out).len(), 2);
    assert_eq!(names(&out.join("release")), ["hello", "share"]);
}

fn running(program: &Path) -> Vec<String> {
    let mut ids = names(Path::new("/proc"));
    ids.retain(|id| {
        let target = fs::read_link(format!("/proc/{id}/exe"));
        target.is_ok_and(|target| target == program)
    });
    ids
}

fn wait_until(what: &str, is_done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !is_done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// To the tool alone, as an editor's stop button does. The app is `yes`, which never ends.
#[test]
fn a_stopped_tool_takes_the_app_with_it() {
    let folder = TempFolder::new("linux-stop");
    let app = app(&folder, Path::new("/usr/bin/yes"));
    let program = app.join("target/desktop/linux/debug/hello");
    let mut tool = command(&app, &["run", "linux"]);
    let mut tool = start(tool.stdout(Stdio::null()).stderr(Stdio::null()));
    wait_until("the app starts", || !running(&program).is_empty());
    let sent = output_of(Command::new("kill").args(["-s", "TERM", "--", &tool.id().to_string()]));
    assert!(sent.status.success());
    assert_eq!(tool.wait().expect("it ends").code(), None, "a signal");
    wait_until("the app ends with the tool", || {
        running(&program).is_empty()
    });
}

/// The stub prints the key's name on both outputs, as `gpg` does.
#[test]
fn a_signed_release_prints_no_name() {
    const NAME: &str = "Zebra Name <zebra@example.com>";
    const FINGERPRINT: &str = "0123456789ABCDEF0123456789ABCDEF01234567";
    let folder = TempFolder::new("linux-sign");
    let app = app(&folder, own_binary());
    let root = app.parent().expect("a parent");
    let log = root.join("gpg.log");
    let gpg = |code: i32| {
        stub(
            &root.join("bin/gpg"),
            &format!(
                r#"printf '%s\n' "$@" >> '{}'
echo 'using "{NAME}"'
echo 'using "{NAME}"' >&2
if [ "$1" = --batch ]; then
    echo 'sec:u:255:22:89ABCDEF01234567:1767000000:::u:::scSC:::+::ed25519:::0:'
    echo 'fpr:::::::::{FINGERPRINT}:'
    echo 'uid:u::::1767000000::22::{NAME}::::::::::0:'
    exit 0
fi
[ "$1" = --armor ] && echo signature > "$6"
exit {code}"#,
                log.display()
            ),
        );
    };
    let words = ["-v", "build", "linux", "release", "--sign", NAME];
    let name = format!("hello-0.3.0-linux-{}.tar.gz", std::env::consts::ARCH);
    let out = app.join("target/desktop/linux");

    gpg(0);
    let output = framebind(&app, &words);
    let (printed, error) = (text(&output.stdout), text(&output.stderr));
    assert_eq!(output.status.code(), Some(0), "{printed}{error}");
    assert!(!format!("{printed}{error}").to_lowercase().contains("zebra"));
    let line =
        format!("/gpg --armor --detach-sign --local-user <identity> --output {name}.asc {name}\n");
    assert!(error.contains(&line), "{error}");
    let list = "/gpg --batch --with-colons --list-secret-keys <identity>\n";
    assert!(error.contains(list), "{error}");
    assert!(error.contains(&format!("/gpg --verify {name}.asc {name}\n")));
    assert!(printed.ends_with(&format!("SIGNATURE: {}/{name}.asc\n", out.display())));
    assert_eq!(
        names(&out),
        [name.clone(), format!("{name}.asc"), "release".into()]
    );
    let given = fs::read_to_string(&log).expect("gpg ran");
    assert!(given.contains(&format!("\n{NAME}\n")), "as one argument");
    assert!(given.contains(&format!("--local-user\n{FINGERPRINT}\n")));

    gpg(2);
    let output = framebind(&app, &words);
    let error = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{error}");
    assert!(error.contains("gpg could not sign the archive"), "{error}");
    assert!(!error.to_lowercase().contains("zebra"), "{error}");
    assert_eq!(names(&out).len(), 3, "the last build stays");

    let output = framebind(&app, &["build", "linux", "release"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(names(&out), [name.as_str(), "release"]);
}
