//! The binary's exit codes and what it prints with them, end to end.

mod support;

use std::process::{Command, Output, Stdio};

use support::TempFolder;

const USAGE_START: &str = "usage: framebind [-v] <doctor|create|build|run|add> [options]";

/// Runs the tool with no SDK and no tools on `PATH`, in the temporary folder, so a command
/// that later lands finds nothing to act on.
fn framebind(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_framebind"))
        .args(arguments)
        .current_dir(std::env::temp_dir())
        .env("PATH", "")
        .env_remove("ANDROID_HOME")
        .env_remove("ANDROID_SERIAL")
        .output()
        .expect("the framebind binary runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("the tool prints UTF-8")
}

#[test]
fn bad_arguments_print_the_usage_and_exit_64() {
    for arguments in [&["install"][..], &[], &["build", "--abi", "mips"]] {
        let output = framebind(arguments);
        assert_eq!(output.status.code(), Some(64), "{arguments:?}");
        assert!(output.stdout.is_empty(), "{arguments:?}");
        let error = text(&output.stderr);
        assert_eq!(error.lines().count(), 2, "{arguments:?}: {error}");
        assert!(
            error
                .lines()
                .nth(1)
                .is_some_and(|line| line.starts_with(USAGE_START)),
            "{arguments:?}: {error}"
        );
    }
}

#[test]
fn create_refuses_a_bad_crate_name_with_64() {
    let folder = TempFolder::new("exit-refused");
    let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
        .args(["create", "Not A Crate", "--offline"])
        .current_dir(&folder.path)
        .env("PATH", "")
        .output()
        .expect("the framebind binary runs");
    assert_eq!(output.status.code(), Some(64));
    let error = text(&output.stderr);
    assert!(
        error.starts_with("the folder's last name is the app's crate name"),
        "{error}"
    );
    let left: Vec<_> = std::fs::read_dir(&folder.path).expect("listed").collect();
    assert!(left.is_empty(), "nothing written");
}

/// The real port end to end: the embedded template written into a new folder, the lock left
/// out by --offline, so no tool runs and nothing reaches the network.
#[test]
fn create_offline_writes_the_app_and_exits_0() {
    let folder = TempFolder::new("exit-written");
    let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
        .args(["create", "hello", "--offline"])
        .current_dir(&folder.path)
        .env("PATH", "")
        .output()
        .expect("the framebind binary runs");
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let app = folder.path.join("hello");
    let manifest =
        std::fs::read_to_string(app.join("framebind-app.properties")).expect("the manifest");
    assert!(manifest.contains("app.android.id = com.example.hello\n"));
    for file in [
        "Cargo.toml",
        ".gitignore",
        "crates/hello/src/lib.rs",
        "crates/hello-android/build.rs",
    ] {
        assert!(app.join(file).is_file(), "{file}");
    }
    assert!(!app.join("Cargo.lock").exists());
    let printed = text(&output.stdout);
    assert!(
        printed.contains("com.example"),
        "the store warning: {printed}"
    );
    let own_program = if cfg!(target_os = "macos") {
        "  framebind doctor\n  framebind run mac  ("
    } else if cfg!(windows) {
        "  framebind doctor\n  framebind run windows  ("
    } else {
        "  framebind doctor\n  framebind run linux  ("
    };
    assert!(printed.contains(own_program), "{printed}");
    assert!(
        printed.ends_with("  framebind run  (the app, on an Android phone or emulator)\n"),
        "{printed}"
    );
}

/// The wrapper script runs after `create` on macOS and Linux, and no other file does. Windows
/// has no mode bits, so this test is Unix only.
#[cfg(unix)]
#[test]
fn create_makes_only_gradlew_executable() {
    use std::os::unix::fs::PermissionsExt;

    let folder = TempFolder::new("exit-mode");
    let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
        .args(["create", "hello", "--offline"])
        .current_dir(&folder.path)
        .env("PATH", "")
        .output()
        .expect("the framebind binary runs");
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let mode = |file: &str| {
        let path = folder.path.join("hello").join(file);
        std::fs::metadata(&path)
            .expect("written")
            .permissions()
            .mode()
            & 0o111
    };
    assert_eq!(
        mode("android/gradlew") & 0o100,
        0o100,
        "the owner runs gradlew"
    );
    for file in [
        "android/gradlew.bat",
        "android/gradle/wrapper/gradle-wrapper.jar",
        "Cargo.toml",
    ] {
        assert_eq!(mode(file), 0, "{file} is not executable");
    }
}

#[test]
fn run_outside_an_app_exits_2_and_a_bad_serial_64() {
    let folder = TempFolder::new("exit-run");
    for (arguments, code, start) in [
        (
            &["run"][..],
            2,
            "no framebind-app.properties in this folder or above",
        ),
        (
            &["run", "--device", "a b"],
            64,
            "--device takes a serial of letters, digits",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
            .args(arguments)
            .current_dir(&folder.path)
            .env("PATH", "")
            .env_remove("ANDROID_SERIAL")
            .output()
            .expect("the framebind binary runs");
        assert_eq!(output.status.code(), Some(code), "{arguments:?}");
        assert!(text(&output.stderr).starts_with(start), "{arguments:?}");
    }
}

#[test]
fn add_outside_an_app_exits_2_bad_64() {
    let folder = TempFolder::new("exit-add");
    for (arguments, code, start) in [
        (
            &["add", "--plugin", "no-such-folder"][..],
            2,
            "no framebind-app.properties in this folder or above",
        ),
        (&["add", "serde"], 2, "no framebind-app.properties"),
        (
            &["add", "--features", "derive"],
            64,
            "framebind add needs a crate",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
            .args(arguments)
            .current_dir(&folder.path)
            .env("PATH", "")
            .output()
            .expect("the framebind binary runs");
        assert_eq!(output.status.code(), Some(code), "{arguments:?}");
        assert!(text(&output.stderr).starts_with(start), "{arguments:?}");
    }
}

/// The write end of a pipe whose read end is already closed, so every write fails at once
/// with a broken pipe, with no race against a reader.
fn closed_pipe() -> Stdio {
    let (reader, writer) = std::io::pipe().expect("a pipe");
    drop(reader);
    Stdio::from(writer)
}

#[test]
fn a_closed_standard_output_ends_quietly_with_0() {
    for arguments in [&["--help"][..], &["--version"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
            .args(arguments)
            .stdout(closed_pipe())
            .output()
            .expect("the framebind binary runs");
        assert_eq!(output.status.code(), Some(0), "{arguments:?}");
        assert!(output.stderr.is_empty(), "{arguments:?}");
    }
}

#[test]
fn a_closed_standard_error_keeps_the_exit_code() {
    // `build` in the temporary folder finds no app: exit 2.
    for (arguments, code) in [(&["install"][..], 64), (&["build"], 2)] {
        let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
            .args(arguments)
            .current_dir(std::env::temp_dir())
            .env("PATH", "")
            .stderr(closed_pipe())
            .output()
            .expect("the framebind binary runs");
        assert_eq!(output.status.code(), Some(code), "{arguments:?}");
    }
}

#[test]
fn version_prints_the_pins_and_exits_0() {
    let output = framebind(&["--version"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let printed = text(&output.stdout);
    assert_eq!(
        printed.lines().next(),
        Some(format!("framebind {}", env!("CARGO_PKG_VERSION")).as_str())
    );
    assert_eq!(printed.lines().count(), 12);
}

#[test]
fn help_names_every_command_and_exits_0() {
    let output = framebind(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    let help = text(&output.stdout);
    for form in [
        "doctor [--fix] [--offline]",
        "create <folder> [--id <application id>] [--name <label>] [--platforms <list>] [--offline]",
        "--platforms takes android, ios, mac, linux and windows joined by commas (all five",
        "build [debug|release] [--abi arm64-v8a|x86_64|all|device] [--allow-screenshots]",
        "run [debug|release] [--device <serial>]",
        "add <crate> [cargo add options]",
        "add --plugin <folder>",
        USAGE_START,
    ] {
        assert!(help.contains(form), "--help lacks {form}");
    }
}
