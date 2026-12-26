//! `create` through the fake system: the folder rule, the writing, the lock and what it prints.

mod apple;
mod blocks;
mod desktop;
mod icon;
mod names;
mod platforms;
mod render;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{STORE_WARNING, create, write_files};
use crate::arguments::CreateOptions;
use crate::create::render::Rendered;
use crate::exit::{Failure, Outcome};
use crate::project::find;
use crate::system::fake::{FakeSystem, RunMode};
use crate::system::{Captured, Os, System};
use crate::tools::exe_name;

/// The home folder of each fake machine, whose `.cargo/bin` holds cargo.
fn home(os: Os) -> &'static str {
    if os == Os::Windows {
        r"C:\Users\me"
    } else {
        "/home/me"
    }
}

/// The folder each fake machine starts the tool in.
fn work(os: Os) -> &'static str {
    if os == Os::Windows {
        r"C:\work"
    } else {
        "/work"
    }
}

/// cargo in the home folder's `.cargo/bin`, with `os`'s name for it.
fn cargo(os: Os) -> PathBuf {
    Path::new(home(os))
        .join(".cargo")
        .join("bin")
        .join(exe_name(os, "cargo"))
}

/// A machine on `os` started in its work folder, with cargo installed, whose
/// `cargo generate-lockfile` exits with `lock_code`.
fn machine(os: Os, lock_code: i32) -> FakeSystem {
    let mut fake = FakeSystem::new(os);
    fake.variable("HOME", home(os)).current_folder(work(os));
    let cargo = cargo(os);
    fake.executable(&cargo);
    let program = cargo.to_str().expect("a test path is UTF-8").to_owned();
    fake.answer(
        &program,
        &["generate-lockfile"],
        Captured::exited(lock_code, "", ""),
    );
    fake
}

/// `create <folder>` with no `--id` or `--name`.
fn options(folder: &str, offline: bool) -> CreateOptions {
    CreateOptions {
        folder: PathBuf::from(folder),
        id: None,
        name: None,
        platforms: None,
        offline,
    }
}

/// The app folder `hello` in `os`'s work folder.
fn app_root(os: Os) -> PathBuf {
    Path::new(work(os)).join("hello")
}

/// Runs `create` and returns what it printed.
fn make_app(
    options: &CreateOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<String, Failure> {
    let mut printed = String::new();
    create(options, verbose, system, &mut |text: &str| {
        printed.push_str(text);
        Ok(())
    })?;
    Ok(printed)
}

fn failure(result: Result<String, Failure>) -> Failure {
    match result {
        Ok(_) => panic!("create succeeded where it must stop"),
        Err(failure) => failure,
    }
}

#[test]
fn a_non_empty_folder_is_setup() {
    let mut fake = machine(Os::MacOs, 0);
    fake.file(&app_root(Os::MacOs).join("notes.txt"), b"mine");
    let stopped = failure(make_app(&options("hello", false), false, &fake));
    assert_eq!(stopped.outcome(), Outcome::Setup);
    assert_eq!(
        stopped.message(),
        Some("the folder for the new app exists and is not empty; pick a new or empty folder")
    );
    assert_eq!(fake.file_paths().len(), 2, "cargo and the file only");
    assert!(fake.invocations().is_empty());
}

#[test]
fn a_file_at_the_folder_is_setup() {
    let mut fake = machine(Os::Linux, 0);
    fake.file(&app_root(Os::Linux), b"a file");
    let stopped = failure(make_app(&options("hello", false), false, &fake));
    assert_eq!(stopped.outcome(), Outcome::Setup);
    assert_eq!(
        stopped.message(),
        Some("a file stands where the new app's folder goes; pick a new or empty folder")
    );
    assert!(fake.invocations().is_empty());
}

#[test]
fn an_unreadable_folder_is_setup() {
    let mut fake = machine(Os::MacOs, 0);
    fake.folder(&app_root(Os::MacOs))
        .unlistable(&app_root(Os::MacOs));
    let stopped = failure(make_app(&options("hello", false), false, &fake));
    assert_eq!(stopped.outcome(), Outcome::Setup);
    assert_eq!(
        stopped.message(),
        Some("the folder for the new app exists and cannot be read; pick a new or empty folder")
    );
    assert_eq!(fake.file_paths(), [cargo(Os::MacOs)], "nothing written");
}

#[test]
fn a_dangling_link_at_the_folder_writes_nothing() {
    let mut fake = machine(Os::MacOs, 0);
    fake.dangling(&app_root(Os::MacOs));
    let stopped = failure(make_app(&options("hello", false), false, &fake));
    assert_eq!(stopped.outcome(), Outcome::Setup);
    assert_eq!(
        stopped.message(),
        Some(
            "the folder for the new app cannot be made (a broken link or a file may stand in its \
             path); nothing is written"
        )
    );
    assert_eq!(fake.file_paths(), [cargo(Os::MacOs)], "nothing written");
    assert!(fake.invocations().is_empty());
}

#[test]
fn an_existing_file_is_never_written_over() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.file(Path::new("/app/notes.txt"), b"mine");
    let files = [Rendered {
        path: PathBuf::from("notes.txt"),
        bytes: b"template".to_vec(),
        executable: false,
    }];
    let stopped = write_files(&fake, Path::new("/app"), &files).expect_err("refused");
    assert_eq!(stopped.outcome(), Outcome::StepFailed);
    assert_eq!(
        stopped.message(),
        Some(
            "a file of the new app is already there, and create writes over nothing; the folder \
             may hold part of the app"
        )
    );
    assert_eq!(
        fake.read(Path::new("/app/notes.txt")).expect("read"),
        b"mine"
    );
}

#[test]
fn an_empty_folder_takes_the_app() {
    let mut fake = machine(Os::MacOs, 0);
    fake.folder(&app_root(Os::MacOs));
    make_app(&options("hello", false), false, &fake).expect("created");
    assert!(fake.is_file(&app_root(Os::MacOs).join("Cargo.toml")));
}

#[test]
fn the_lock_is_made_after_writing() {
    for os in Os::ALL {
        let fake = machine(os, 0);
        make_app(&options("hello", false), false, &fake).expect("created");
        let written = fake.file_paths().len();
        let recorded = fake.recorded();
        assert_eq!(recorded.len(), 1, "{os:?}: one run, the lock");
        let (mode, lock) = &recorded[0];
        assert_eq!(
            *mode,
            RunMode::Streamed,
            "{os:?}: cargo's output on the terminal"
        );
        assert_eq!(lock.program(), cargo(os), "{os:?}");
        assert_eq!(lock.arguments(), [OsString::from("generate-lockfile")]);
        assert_eq!(lock.folder(), app_root(os), "{os:?}: in the new workspace");
        assert!(
            lock.variables_set()
                .iter()
                .any(|(name, value)| name == "RUSTUP_AUTO_INSTALL" && value == "0"),
            "{os:?}: the shim downloads no toolchain"
        );
        assert_eq!(
            fake.files_at_runs(),
            [written],
            "{os:?}: every file was written before the lock ran"
        );
    }
}

#[test]
fn offline_leaves_the_lock_out() {
    // No cargo on this machine: --offline needs none.
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.current_folder("/work");
    let printed = make_app(&options("hello", true), false, &fake).expect("created");
    assert!(fake.invocations().is_empty(), "no tool ran");
    assert!(fake.is_file(&app_root(Os::MacOs).join("Cargo.toml")));
    assert!(!fake.exists(&app_root(Os::MacOs).join("Cargo.lock")));
    assert!(printed.contains("Cargo.lock is not made (--offline); the first build makes it.\n"));
}

#[test]
fn a_failed_lock_keeps_the_files() {
    let fake = machine(Os::MacOs, 101);
    let stopped = failure(make_app(&options("hello", false), false, &fake));
    assert_eq!(stopped.outcome(), Outcome::StepFailed);
    assert_eq!(
        stopped.message(),
        Some(
            "cargo generate-lockfile failed in the new app; its error is above. The app's files \
             are written, and the first build makes Cargo.lock"
        )
    );
    assert!(fake.is_file(&app_root(Os::MacOs).join("Cargo.toml")));
    assert!(fake.is_file(&app_root(Os::MacOs).join("framebind-app.properties")));
}

#[test]
fn no_cargo_is_setup_and_keeps_the_files() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.current_folder("/work").variable("HOME", "/home/me");
    let stopped = failure(make_app(&options("hello", false), false, &fake));
    assert_eq!(stopped.outcome(), Outcome::Setup);
    assert_eq!(
        stopped.message(),
        Some(
            "cargo is not in PATH or ~/.cargo/bin, so Cargo.lock is not made. The app's files are \
             written, and the first build makes Cargo.lock once Rust is installed"
        )
    );
    assert!(fake.is_file(&app_root(Os::MacOs).join("Cargo.toml")));
}

#[test]
fn a_refused_name_writes_nothing() {
    let fake = machine(Os::MacOs, 0);
    let stopped = failure(make_app(&options("Hello", false), false, &fake));
    assert_eq!(stopped.outcome(), Outcome::BadArguments);
    assert_eq!(fake.file_paths(), [cargo(Os::MacOs)], "nothing written");
    assert!(fake.invocations().is_empty());
}

#[test]
fn a_given_label_or_id_is_checked() {
    let refused = [
        CreateOptions {
            name: Some("Notes & Lists".to_owned()),
            ..options("hello", false)
        },
        CreateOptions {
            id: Some("com.example.class".to_owned()),
            ..options("hello", false)
        },
    ];
    for given in refused {
        let fake = machine(Os::MacOs, 0);
        let stopped = failure(make_app(&given, false, &fake));
        assert_eq!(stopped.outcome(), Outcome::BadArguments, "{given:?}");
        assert_eq!(fake.file_paths(), [cargo(Os::MacOs)], "nothing written");
    }
}

#[test]
fn an_absolute_folder_is_used_as_given() {
    let fake = machine(Os::MacOs, 0);
    make_app(&options("/elsewhere/apps/hello", true), false, &fake).expect("created");
    assert!(fake.is_file(Path::new("/elsewhere/apps/hello/Cargo.toml")));
}

#[test]
fn the_example_id_prints_the_store_warning() {
    let fake = machine(Os::MacOs, 0);
    let printed = make_app(&options("hello", false), false, &fake).expect("created");
    assert!(printed.contains(STORE_WARNING), "{printed}");
    let fake = machine(Os::MacOs, 0);
    let own = CreateOptions {
        id: Some("org.example.hello".to_owned()),
        ..options("hello", false)
    };
    let printed = make_app(&own, false, &fake).expect("created");
    assert!(!printed.contains(STORE_WARNING), "{printed}");
}

#[test]
fn the_printed_lines_quote_no_argument() {
    let fake = machine(Os::MacOs, 0);
    let given = CreateOptions {
        id: Some("org.quoted.zebra".to_owned()),
        name: Some("Quoted Label".to_owned()),
        ..options("/quoted/path/hello", false)
    };
    let printed = make_app(&given, false, &fake).expect("created");
    for value in ["zebra", "Quoted Label", "quoted"] {
        assert!(!printed.contains(value), "{value} in {printed}");
    }
    assert!(printed.is_ascii());
    assert!(printed.contains("framebind doctor"));
    assert!(printed.contains("framebind run"));
}

#[test]
fn the_written_manifest_reads_as_an_app() {
    let mut fake = machine(Os::MacOs, 0);
    let given = CreateOptions {
        id: Some("org.example.hello".to_owned()),
        ..options("hello", false)
    };
    make_app(&given, false, &fake).expect("created");
    fake.current_folder("/work/hello/crates/hello");
    let app = find(&fake).expect("the tool reads its own manifest");
    assert_eq!(app.android_id, "org.example.hello");
    assert_eq!(app.android_module, ":app");
    assert_eq!(app.android_project, Path::new("/work/hello/android"));
    assert_eq!(app.rust_workspace, Path::new("/work/hello/."));
}

#[test]
fn an_executable_file_gets_the_bit() {
    for os in Os::ALL {
        let fake = FakeSystem::new(os);
        let files = [
            Rendered {
                path: PathBuf::from("run"),
                bytes: b"#!/bin/sh\n".to_vec(),
                executable: true,
            },
            Rendered {
                path: PathBuf::from("notes.txt"),
                bytes: b"text\n".to_vec(),
                executable: false,
            },
        ];
        write_files(&fake, Path::new("/app"), &files).expect("written");
        // On Windows a file that exists runs, so the bit is not asked for there.
        assert!(fake.is_executable(Path::new("/app/run")), "{os:?}");
        assert_eq!(
            fake.is_executable(Path::new("/app/notes.txt")),
            os == Os::Windows,
            "{os:?}"
        );
        assert_eq!(
            fake.read(Path::new("/app/run")).expect("read"),
            b"#!/bin/sh\n"
        );
    }
}

#[test]
fn gradlew_is_executable_on_unix() {
    for os in [Os::MacOs, Os::Linux] {
        let fake = machine(os, 0);
        make_app(&options("hello", true), false, &fake).expect("created");
        let android = app_root(os).join("android");
        assert!(fake.has_executable_bit(&android.join("gradlew")), "{os:?}");
        let batch = android.join("gradlew.bat");
        assert!(
            !fake.has_executable_bit(&batch),
            "{os:?}: only gradlew runs"
        );
    }
}

#[test]
fn windows_writes_no_executable_bit() {
    let fake = machine(Os::Windows, 0);
    make_app(&options("hello", true), false, &fake).expect("created");
    let gradlew = app_root(Os::Windows).join("android").join("gradlew");
    assert!(fake.is_file(&gradlew));
    assert!(!fake.has_executable_bit(&gradlew));
}
