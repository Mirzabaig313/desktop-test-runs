//! The port's own types, the real port on this machine's file system and processes, and the
//! fake's rules.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::fake::{FakeSystem, RunMode, TempFolder, non_utf8_argument, with_slashes};
use super::{
    Captured, ErrorTo, FirstEnd, Invocation, MAX_CAPTURE_BYTES, MAX_CHECK_RUN_MS,
    MAX_INPUT_LINE_BYTES, MAX_LINE_BYTES, MAX_READ_BYTES, Os, RealSystem, Status, System,
    read_answer, read_capped, read_lines,
};

/// Handed nothing of the tool's, a program still runs to its end and its exit code is read. The
/// program is this test's own: Windows' `cmd.exe` gives up without an output to write to.
#[test]
fn a_started_server_reports_its_exit() {
    let program = std::env::current_exe().expect("this program");
    for (word, code) in [("--list", 0), ("--no-such-option", 101)] {
        let invocation = Invocation::new(&program, std::env::temp_dir()).arg(word);
        let status = RealSystem.start_server(&invocation).expect("runs");
        assert_eq!(status, Status { code: Some(code) }, "{word}");
    }
}

#[test]
fn a_command_line_quotes_arguments_with_spaces() {
    let invocation = Invocation::new("/sdk/tools/sdkmanager", "/work")
        .arg("platforms;android-36")
        .arg("a b")
        .arg("")
        .arg("say \"hi\"");
    assert_eq!(
        invocation.command_line(),
        "/sdk/tools/sdkmanager platforms;android-36 \"a b\" \"\" \"say \\\"hi\\\"\""
    );
}

#[test]
fn an_invocation_keeps_its_variables_in_order() {
    let invocation = Invocation::new("/bin/cargo", "/work")
        .args(["pkgid", "framebind-android"])
        .set("RUSTUP_AUTO_INSTALL", "0")
        .set("PATH", "/bin")
        .remove("RUSTFLAGS");
    assert_eq!(invocation.program(), Path::new("/bin/cargo"));
    assert_eq!(invocation.folder(), Path::new("/work"));
    assert_eq!(
        invocation.arguments(),
        [OsString::from("pkgid"), OsString::from("framebind-android")]
    );
    assert_eq!(
        invocation.variables_set(),
        [
            ("RUSTUP_AUTO_INSTALL".to_owned(), OsString::from("0")),
            ("PATH".to_owned(), OsString::from("/bin")),
        ]
    );
    assert_eq!(invocation.variables_removed(), ["RUSTFLAGS".to_owned()]);
}

#[test]
fn captured_lines_drop_carriage_returns() {
    let captured = Captured {
        status: Status { code: Some(0) },
        output: b"one\r\ntwo\n\nthree".to_vec(),
        error: b"warning\r\n".to_vec(),
    };
    assert_eq!(captured.output_lines(), ["one", "two", "", "three"]);
    assert_eq!(captured.error_lines(), ["warning"]);
    assert!(captured.status.succeeded());
    assert!(!Status { code: Some(1) }.succeeded());
    assert!(!Status { code: None }.succeeded());
}

#[test]
fn a_capture_keeps_its_limit_and_drains() {
    let mut source: &[u8] = b"0123456789";
    let kept = read_capped(&mut source, 4).expect("an in-memory read");
    assert_eq!(kept, b"0123");
    assert!(source.is_empty(), "the rest is read and dropped");
    let mut short: &[u8] = b"01";
    assert_eq!(read_capped(&mut short, 4).expect("read"), b"01");
}

#[test]
fn the_real_port_names_this_machine() {
    let expected = if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::MacOs
    } else {
        Os::Linux
    };
    assert_eq!(RealSystem.os(), expected);
}

#[test]
fn the_real_port_refuses_an_oversized_file() {
    let folder = TempFolder::new("read-limit");
    let path = folder.path().join("big.properties");
    let limit = usize::try_from(MAX_READ_BYTES).expect("the limit fits in memory");
    std::fs::write(&path, vec![b'a'; limit]).expect("write");
    assert_eq!(RealSystem.read(&path).expect("at the limit").len(), limit);
    std::fs::write(&path, vec![b'a'; limit + 1]).expect("write");
    let error = RealSystem.read(&path).expect_err("over the limit");
    assert_eq!(error.kind(), ErrorKind::FileTooLarge);
}

#[test]
fn the_real_port_writes_lists_and_marks_files() {
    let folder = TempFolder::new("files");
    let nested = folder.path().join("a").join("b");
    RealSystem.create_dir_all(&nested).expect("create");
    let file = nested.join("gradlew");
    RealSystem.write(&file, b"#!/bin/sh\n").expect("write");
    RealSystem.write(&nested.join("a.txt"), b"").expect("write");
    assert!(RealSystem.exists(&nested));
    assert!(!RealSystem.is_file(&nested));
    assert!(RealSystem.is_file(&file));
    assert!(!RealSystem.exists(&nested.join("none")));
    assert_eq!(
        RealSystem.list_dir(&nested).expect("list"),
        [OsString::from("a.txt"), OsString::from("gradlew")]
    );
    assert_eq!(RealSystem.read(&file).expect("read"), b"#!/bin/sh\n");
    // Windows has no executable bit: a file that exists runs there.
    assert_eq!(RealSystem.is_executable(&file), cfg!(windows));
    RealSystem.set_executable(&file).expect("mark");
    assert!(RealSystem.is_executable(&file));
    assert!(!RealSystem.is_executable(&nested));
}

/// The test binary itself is a program present on every OS: `--help` prints its usage and exits
/// 0; an unknown option exits with an error.
fn this_test_binary() -> PathBuf {
    std::env::current_exe().expect("the test binary's path")
}

#[test]
fn the_real_port_captures_a_programs_output() {
    let folder = TempFolder::new("run");
    let helped = RealSystem
        .run(&Invocation::new(this_test_binary(), folder.path()).arg("--help"))
        .expect("the test binary runs");
    assert!(helped.status.succeeded());
    assert!(!helped.output.is_empty());
    assert!(helped.output.len() <= MAX_CAPTURE_BYTES);
    let refused = RealSystem
        .run(&Invocation::new(this_test_binary(), folder.path()).arg("--no-such-option"))
        .expect("the test binary runs");
    assert!(!refused.status.succeeded());
    assert!(!refused.error.is_empty());
}

#[test]
fn the_real_port_reports_a_missing_program() {
    let folder = TempFolder::new("missing");
    let missing = folder.path().join("no-such-tool");
    let error = RealSystem
        .run(&Invocation::new(&missing, folder.path()))
        .expect_err("nothing to run");
    assert_eq!(error.kind(), ErrorKind::NotFound);
}

#[test]
fn the_fake_records_and_answers_invocations() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.answer(
        "/bin/cargo",
        &["pkgid", "framebind-android"],
        Captured::exited(0, "path+file:///a#0.1.0\n", ""),
    );
    let invocation = Invocation::new("/bin/cargo", "/work").args(["pkgid", "framebind-android"]);
    let captured = fake.run(&invocation).expect("answered");
    assert_eq!(captured.output_lines(), ["path+file:///a#0.1.0"]);
    let status = fake.stream(&invocation).expect("answered");
    assert!(status.succeeded());
    assert_eq!(fake.invocations(), [invocation.clone(), invocation]);
}

#[test]
fn a_unix_run_is_recorded_with_slashes() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.answer(
        "/bin/cargo",
        &["--path", "/work/plugin/rust"],
        Captured::exited(0, "", ""),
    );
    // Each path is joined as the code under test joins it, with this machine's separator.
    let program = Path::new("/bin").join("cargo");
    let rust = Path::new("/work").join("plugin").join("rust");
    let run = Invocation::new(program, Path::new("/work").join("app"))
        .args([OsString::from("--path"), rust.clone().into_os_string()]);
    fake.run(&run.set("RUST", rust.clone())).expect("answered");
    let recorded = &fake.invocations()[0];
    assert_eq!(recorded.program().as_os_str(), "/bin/cargo");
    assert_eq!(recorded.arguments(), ["--path", "/work/plugin/rust"]);
    assert_eq!(recorded.folder().as_os_str(), "/work/app");
    assert_eq!(recorded.variables_set()[0].1, rust, "kept as it was made");
}

#[test]
fn a_fake_windows_run_keeps_its_separators() {
    let argument = r"C:\work\plugin/rust";
    let fake = fake_answering(r"C:\bin\cargo.exe", &[argument]);
    fake.run(&Invocation::new(r"C:\bin\cargo.exe", r"C:\work").arg(argument))
        .expect("answered");
    let recorded = &fake.invocations()[0];
    assert_eq!(recorded.program().as_os_str(), r"C:\bin\cargo.exe");
    assert_eq!(recorded.arguments(), [argument]);
    assert_eq!(recorded.folder().as_os_str(), r"C:\work");
}

#[test]
fn only_the_named_separator_becomes_a_slash() {
    assert_eq!(with_slashes(r"/a\b/c".as_ref(), '\\'), "/a/b/c");
    assert_eq!(with_slashes(r"/a\b/c".as_ref(), '/'), r"/a\b/c");
    assert_eq!(
        with_slashes(&non_utf8_argument(), '\\'),
        non_utf8_argument()
    );
}

#[test]
fn queued_answers_come_in_order_then_repeat() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.answer(
        "/bin/rustup",
        &["toolchain", "list"],
        Captured::exited(0, "", ""),
    )
    .answer(
        "/bin/rustup",
        &["toolchain", "list"],
        Captured::exited(0, "1.101.0\n", ""),
    );
    let invocation = Invocation::new("/bin/rustup", "/").args(["toolchain", "list"]);
    let first = fake.run(&invocation).expect("answered");
    assert!(first.output.is_empty());
    for _ in 0..2 {
        let later = fake.run(&invocation).expect("answered");
        assert_eq!(later.output_lines(), ["1.101.0"]);
    }
}

#[test]
#[should_panic(expected = "unexpected invocation: /bin/cargo [\"build\"]")]
fn an_unexpected_invocation_fails_the_test() {
    let fake = FakeSystem::new(Os::Linux);
    drop(fake.run(&Invocation::new("/bin/cargo", "/work").arg("build")));
}

#[test]
fn the_fake_reads_variables_as_its_os_does() {
    let mut fake = FakeSystem::new(Os::Windows);
    fake.variable("Path", r"C:\bin");
    assert_eq!(fake.var("PATH"), Some(OsString::from(r"C:\bin")));
    let mut fake = FakeSystem::new(Os::Linux);
    fake.variable("Path", "/bin");
    assert_eq!(fake.var("PATH"), None);
    assert_eq!(fake.var("Path"), Some(OsString::from("/bin")));
}

#[test]
fn the_fake_keeps_files_folders_and_input() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.current_folder("/work/app")
        .file(Path::new("/work/app/a.txt"), b"a")
        .input("y");
    assert_eq!(fake.current_dir().expect("set"), Path::new("/work/app"));
    assert!(fake.exists(Path::new("/work")));
    assert!(!fake.is_file(Path::new("/work")));
    assert!(fake.is_file(Path::new("/work/app/a.txt")));
    fake.create_dir_all(Path::new("/work/app/b"))
        .expect("create");
    fake.write(Path::new("/work/app/b/c.txt"), b"c")
        .expect("write");
    assert_eq!(
        fake.list_dir(Path::new("/work/app")).expect("list"),
        [OsString::from("a.txt"), OsString::from("b")]
    );
    assert_eq!(
        fake.read(Path::new("/work/app/b/c.txt")).expect("read"),
        b"c"
    );
    assert!(!fake.is_executable(Path::new("/work/app/a.txt")));
    fake.set_executable(Path::new("/work/app/a.txt"))
        .expect("mark");
    assert!(fake.is_executable(Path::new("/work/app/a.txt")));
    assert_eq!(
        fake.read(Path::new("/none")).expect_err("missing").kind(),
        ErrorKind::NotFound
    );
    assert_eq!(fake.read_line().expect("queued"), Some("y".to_owned()));
    assert_eq!(fake.read_line().expect("end of input"), None);
}

#[test]
fn the_fake_refuses_a_file_over_the_limit() {
    let limit = usize::try_from(MAX_READ_BYTES).expect("the limit fits in memory");
    let mut fake = FakeSystem::new(Os::Linux);
    fake.file(Path::new("/big"), &vec![b'a'; limit + 1]);
    assert_eq!(
        fake.read(Path::new("/big")).expect_err("over").kind(),
        ErrorKind::FileTooLarge
    );
}

#[test]
fn windows_marks_no_file_executable() {
    let mut fake = FakeSystem::new(Os::Windows);
    fake.file(Path::new("C:/a/gradlew.bat"), b"");
    assert!(fake.is_executable(Path::new("C:/a/gradlew.bat")));
    fake.set_executable(Path::new("C:/a/gradlew.bat"))
        .expect("a no-op");
    assert!(!fake.is_executable(Path::new("C:/a")));
}

/// A fake on Windows that answers every run of `program` with `arguments`.
fn fake_answering(program: &str, arguments: &[&str]) -> FakeSystem {
    let mut fake = FakeSystem::new(Os::Windows);
    fake.answer(program, arguments, Captured::exited(0, "", ""));
    fake
}

#[test]
fn an_unsafe_batch_run_never_starts() {
    let cases: [(&str, &str); 5] = [
        (r"C:\sdk\bin\sdkmanager.bat", "a&calc"),
        (r"C:\sdk\bin\sdkmanager.BAT", "%PATH%"),
        (r"C:\app\gradlew.cmd", "a\nb"),
        (r"C:\a&b\gradlew.bat", "assembleDebug"),
        (r"C:\a%b\gradlew.CMD", "assembleDebug"),
    ];
    for (program, argument) in cases {
        let fake = fake_answering(program, &[argument]);
        let invocation = Invocation::new(program, r"C:\app").arg(argument);
        for refused in [
            fake.run(&invocation).map(|_| ()),
            fake.capture_output(&invocation).map(|_| ()),
            fake.stream(&invocation).map(|_| ()),
        ] {
            let error = refused.expect_err("refused");
            assert_eq!(
                error.kind(),
                ErrorKind::InvalidInput,
                "{program} {argument}"
            );
        }
        assert!(fake.invocations().is_empty(), "{program}: never started");
    }
    let program = r"C:\sdk\bin\sdkmanager.bat";
    let invocation = Invocation::new(program, r"C:\app").arg(non_utf8_argument());
    let fake = FakeSystem::new(Os::Windows);
    let error = fake.run(&invocation).expect_err("refused");
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
}

#[test]
fn a_safe_batch_run_and_other_programs_start() {
    for (program, argument) in [
        (r"C:\sdk\bin\sdkmanager.bat", "platforms;android-36"),
        (r"C:\Program Files\x\gradlew.bat", "--stacktrace"),
        ("/usr/bin/adb", "a&b"),
        (r"C:\sdk\adb.exe", "%PATH%"),
    ] {
        let fake = fake_answering(program, &[argument]);
        let invocation = Invocation::new(program, r"C:\app").arg(argument);
        assert!(fake.run(&invocation).is_ok(), "{program} {argument}");
    }
}

#[test]
fn the_real_port_refuses_an_unsafe_batch_run() {
    let folder = TempFolder::new("batch");
    let program = folder.path().join("gradlew.bat");
    let invocation = Invocation::new(&program, folder.path()).arg("a&b");
    let error = RealSystem.run(&invocation).expect_err("refused");
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    let error = RealSystem.capture_output(&invocation).expect_err("refused");
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    let error = RealSystem.stream(&invocation).expect_err("refused");
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
}

#[test]
fn capture_output_leaves_standard_error_out() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.answer(
        "/bin/cargo",
        &["pkgid"],
        Captured::exited(1, "out\n", "err\n"),
    );
    let invocation = Invocation::new("/bin/cargo", "/").arg("pkgid");
    let captured = fake.capture_output(&invocation).expect("answered");
    assert_eq!(captured.output_lines(), ["out"]);
    assert!(captured.error.is_empty());
    assert_eq!(fake.run(&invocation).expect("answered").error, b"err\n");
    assert!(!fake.stream(&invocation).expect("answered").succeeded());
    let modes: Vec<RunMode> = fake.recorded().into_iter().map(|(mode, _)| mode).collect();
    assert_eq!(
        modes,
        [
            RunMode::OutputCaptured,
            RunMode::Captured,
            RunMode::Streamed
        ]
    );
}

#[test]
fn an_overlong_answer_is_cut_and_drained() {
    let limit = usize::try_from(MAX_INPUT_LINE_BYTES).expect("fits");
    let mut fake = FakeSystem::new(Os::Linux);
    fake.input(&"x".repeat(limit * 3 + 5)).input("y");
    assert_eq!(fake.read_line().expect("read"), Some("x".repeat(limit)));
    assert_eq!(fake.read_line().expect("read"), Some("y".to_owned()));
    assert_eq!(fake.read_line().expect("end"), None);
}

#[test]
fn an_answer_drops_its_line_ending() {
    let mut input: &[u8] = b"y\r\nY\n\nn";
    assert_eq!(read_answer(&mut input).expect("read"), Some("y".to_owned()));
    assert_eq!(read_answer(&mut input).expect("read"), Some("Y".to_owned()));
    assert_eq!(read_answer(&mut input).expect("read"), Some(String::new()));
    assert_eq!(read_answer(&mut input).expect("read"), Some("n".to_owned()));
    assert_eq!(read_answer(&mut input).expect("end"), None);
    let mut invalid: &[u8] = b"\xffy\n";
    assert_eq!(
        read_answer(&mut invalid).expect("read"),
        Some("\u{fffd}y".to_owned())
    );
}

#[test]
fn the_real_port_writes_new_files_only() {
    let folder = TempFolder::new("write-new");
    let file = folder.path().join("notes.txt");
    RealSystem.write_new(&file, b"first").expect("a new file");
    let again = RealSystem.write_new(&file, b"second").expect_err("refused");
    assert_eq!(again.kind(), ErrorKind::AlreadyExists);
    assert_eq!(RealSystem.read(&file).expect("read"), b"first");
    let on_folder = RealSystem
        .write_new(folder.path(), b"x")
        .expect_err("a folder is refused");
    assert_eq!(on_folder.kind(), ErrorKind::AlreadyExists);
}

/// Windows' `PermissionDenied` for a folder in the file's place becomes the port's answer, on
/// every system the test runs on; a refusal with nothing there keeps its kind, and so does any
/// other error.
#[test]
fn a_refusal_names_what_is_there() {
    let folder = TempFolder::new("refused");
    let kind = |path: &Path, kind: ErrorKind| {
        super::real::refused_as_taken(path, std::io::Error::from(kind)).kind()
    };
    let missing = folder.path().join("missing");
    let denied = ErrorKind::PermissionDenied;
    assert_eq!(kind(folder.path(), denied), ErrorKind::AlreadyExists);
    assert_eq!(kind(&missing, denied), denied);
    let full = ErrorKind::StorageFull;
    assert_eq!(kind(folder.path(), full), full);
}

/// A link is never followed, even one that points nowhere: the file it names is not made.
/// Unix only, as making a link needs `std::os::unix::fs::symlink`; the rule on Windows is
/// `CREATE_NEW`'s, which no test checks.
#[cfg(unix)]
#[test]
fn the_real_port_never_writes_through_a_link() {
    let folder = TempFolder::new("write-link");
    let target = folder.path().join("target.txt");
    let link = folder.path().join("link.txt");
    std::os::unix::fs::symlink(&target, &link).expect("a link");
    let refused = RealSystem.write_new(&link, b"x").expect_err("refused");
    assert_eq!(refused.kind(), ErrorKind::AlreadyExists);
    assert!(!target.exists(), "nothing written through the link");
}

#[test]
fn the_fake_writes_new_files_only() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.file(Path::new("/a/old.txt"), b"old")
        .dangling(Path::new("/a/link"));
    for taken in ["/a/old.txt", "/a", "/a/link"] {
        let refused = fake.write_new(Path::new(taken), b"x").expect_err(taken);
        assert_eq!(refused.kind(), ErrorKind::AlreadyExists, "{taken}");
    }
    assert_eq!(fake.read(Path::new("/a/old.txt")).expect("read"), b"old");
    assert!(!fake.exists(Path::new("/a/link")));
    assert!(fake.create_dir_all(Path::new("/a/link/b")).is_err());
    fake.write_new(Path::new("/a/new.txt"), b"new")
        .expect("a new file");
    fake.unlistable(Path::new("/a"));
    assert_eq!(
        fake.list_dir(Path::new("/a")).expect_err("refused").kind(),
        ErrorKind::PermissionDenied
    );
}

#[test]
fn the_real_port_replaces_a_file_whole() {
    let folder = TempFolder::new("replace");
    let file = folder.path().join("settings.gradle.kts");
    std::fs::write(&file, b"old").expect("the old file");
    RealSystem.replace(&file, b"new").expect("replaced");
    assert_eq!(RealSystem.read(&file).expect("read"), b"new");
    let names = RealSystem.list_dir(folder.path()).expect("listed");
    assert_eq!(names, [OsString::from("settings.gradle.kts")]);
}

/// A file cannot be renamed over a folder that holds a file, so the rename step fails after the
/// temporary file is written: the folder stays as it was, and no temporary file is left.
#[test]
fn a_failed_replace_leaves_no_temporary_file() {
    let folder = TempFolder::new("replace-failed");
    let blocked = folder.path().join("blocked");
    std::fs::create_dir_all(blocked.join("inside")).expect("a folder in the way");
    RealSystem
        .replace(&blocked, b"new")
        .expect_err("a folder is not replaced");
    assert!(blocked.join("inside").is_dir());
    let names = RealSystem.list_dir(folder.path()).expect("listed");
    assert_eq!(names, [OsString::from("blocked")]);
}

#[test]
fn the_fake_replaces_unless_told_to_refuse() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.file(Path::new("/a/one.txt"), b"old")
        .file(Path::new("/a/two.txt"), b"old")
        .refuse_replace(Path::new("/a/two.txt"));
    fake.replace(Path::new("/a/one.txt"), b"new")
        .expect("replaced");
    assert_eq!(fake.read(Path::new("/a/one.txt")).expect("read"), b"new");
    fake.replace(Path::new("/a/two.txt"), b"new")
        .expect_err("refused");
    assert_eq!(fake.read(Path::new("/a/two.txt")).expect("read"), b"old");
}

/// A link is followed to its target, as `std::fs::canonicalize` does. Unix only, as making a
/// link needs `std::os::unix::fs::symlink`.
#[cfg(unix)]
#[test]
fn the_real_port_resolves_a_link() {
    let folder = TempFolder::new("resolve");
    let target = folder.path().join("target");
    std::fs::create_dir_all(&target).expect("the target");
    let link = folder.path().join("link");
    std::os::unix::fs::symlink(&target, &link).expect("a link");
    let resolved = RealSystem.resolve(&link).expect("resolved");
    assert_eq!(resolved, RealSystem.resolve(&target).expect("resolved"));
    assert!(resolved.ends_with("target"));
    let missing = RealSystem
        .resolve(&folder.path().join("missing"))
        .expect_err("nothing there");
    assert_eq!(missing.kind(), ErrorKind::NotFound);
}

#[test]
fn the_fake_resolves_its_links() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.folder(Path::new("/b/c"))
        .folder(Path::new("/a"))
        .link(Path::new("/a/l"), Path::new("/b"));
    assert_eq!(
        fake.resolve(Path::new("/a/l/c")).expect("resolved"),
        PathBuf::from("/b/c")
    );
    assert_eq!(
        fake.resolve(Path::new("/a")).expect("resolved"),
        PathBuf::from("/a")
    );
    fake.link(Path::new("/a/gone"), Path::new("/nowhere"));
    let missing = fake
        .resolve(Path::new("/a/gone"))
        .expect_err("nothing there");
    assert_eq!(missing.kind(), ErrorKind::NotFound);
}

/// Unix only, as a file's mode bits are Unix's.
#[cfg(unix)]
#[test]
fn a_replaced_file_keeps_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    let folder = TempFolder::new("replace-mode");
    let file = folder.path().join("framebind-app.properties");
    std::fs::write(&file, b"old").expect("the old file");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("0600");
    RealSystem.replace(&file, b"new").expect("replaced");
    let mode = std::fs::metadata(&file)
        .expect("metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(RealSystem.read(&file).expect("read"), b"new");
}

#[test]
fn a_read_only_file_is_not_replaced() {
    let folder = TempFolder::new("replace-read-only");
    let file = folder.path().join("settings.gradle.kts");
    std::fs::write(&file, b"old").expect("the old file");
    let mut permissions = std::fs::metadata(&file).expect("metadata").permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&file, permissions).expect("read only");
    let refused = RealSystem.replace(&file, b"new").expect_err("refused");
    assert_eq!(refused.kind(), ErrorKind::PermissionDenied);
    assert_eq!(RealSystem.read(&file).expect("read"), b"old");
    let names = RealSystem.list_dir(folder.path()).expect("listed");
    assert_eq!(names, [OsString::from("settings.gradle.kts")]);
}

/// Unix only, as making a link needs `std::os::unix::fs::symlink`.
#[cfg(unix)]
#[test]
fn a_linked_file_is_not_replaced() {
    let folder = TempFolder::new("replace-link");
    let target = folder.path().join("target.kts");
    std::fs::write(&target, b"old").expect("the target");
    let link = folder.path().join("build.gradle.kts");
    std::os::unix::fs::symlink(&target, &link).expect("a link");
    let refused = RealSystem.replace(&link, b"new").expect_err("refused");
    assert_eq!(refused.kind(), ErrorKind::InvalidInput);
    assert_eq!(RealSystem.read(&target).expect("read"), b"old");
    assert!(
        std::fs::symlink_metadata(&link)
            .expect("still there")
            .file_type()
            .is_symlink()
    );
}

/// Every line `read_lines` hands over, as owned text.
fn lines_of(mut input: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    read_lines(&mut input, &mut |line| found.push(line.to_owned())).expect("read");
    found
}

#[test]
fn lines_come_without_their_endings() {
    assert_eq!(lines_of(b"a\r\nb\n\nc"), ["a", "b", "", "c"]);
    assert!(lines_of(b"").is_empty());
    assert_eq!(lines_of(b"\xffz\n"), ["\u{fffd}z"]);
}

#[test]
fn an_overlong_line_is_cut() {
    let mut input = vec![b'x'; MAX_LINE_BYTES * 3 + 7];
    input.extend(b"\nnext\n");
    let found = lines_of(&input);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].len(), MAX_LINE_BYTES);
    assert_eq!(found[1], "next");
}

#[test]
fn a_line_at_the_bound_stays_whole() {
    let mut input = vec![b'y'; MAX_LINE_BYTES - 1];
    input.extend(b"\nz\n");
    let found = lines_of(&input);
    assert_eq!(found, ["y".repeat(MAX_LINE_BYTES - 1), "z".to_owned()]);
}

#[test]
fn the_fake_answers_line_by_line() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.answer(
        "/usr/bin/nm",
        &["-u", "/a.out"],
        Captured::exited(0, "one\ntwo\n", "warning\n"),
    );
    let invocation = Invocation::new("/usr/bin/nm", "/work").args(["-u", "/a.out"]);
    let mut found = Vec::new();
    let kept = fake
        .run_lines(&invocation, ErrorTo::Kept, &mut |line| {
            found.push(line.to_owned());
        })
        .expect("answered");
    assert_eq!(found, ["one", "two"]);
    assert!(kept.status.succeeded());
    assert!(kept.output.is_empty());
    assert_eq!(kept.error_lines(), ["warning"]);
    let terminal = fake
        .run_lines(&invocation, ErrorTo::Terminal, &mut |_| {})
        .expect("answered");
    assert!(terminal.error.is_empty());
    assert_eq!(fake.recorded().len(), 2);
}

#[test]
fn the_real_port_reads_lines() {
    let folder = TempFolder::new("lines");
    let mut count = 0_usize;
    let kept = RealSystem
        .run_lines(
            &Invocation::new(this_test_binary(), folder.path()).arg("--help"),
            ErrorTo::Kept,
            &mut |_| count += 1,
        )
        .expect("the test binary runs");
    assert!(kept.status.succeeded());
    assert!(count > 0);
    let refused = RealSystem
        .run_lines(
            &Invocation::new(this_test_binary(), folder.path()).arg("--no-such-option"),
            ErrorTo::Kept,
            &mut |_| {},
        )
        .expect("the test binary runs");
    assert!(!refused.status.succeeded());
    assert!(!refused.error.is_empty());
}

#[test]
fn the_real_port_removes_a_folder() {
    let folder = TempFolder::new("remove");
    let target = folder.path().join("out");
    std::fs::create_dir_all(target.join("inner")).expect("folders");
    std::fs::write(target.join("inner/file"), b"x").expect("file");
    RealSystem.remove_dir_all(&target).expect("removed");
    assert!(!target.exists());
    RealSystem
        .remove_dir_all(&target)
        .expect("a folder that is not there is already removed");
}

/// Unix only, as making a link needs `std::os::unix::fs::symlink`.
#[cfg(unix)]
#[test]
fn a_linked_folder_is_unlinked_not_followed() {
    let folder = TempFolder::new("remove-link");
    let kept = folder.path().join("kept");
    std::fs::create_dir_all(&kept).expect("folder");
    std::fs::write(kept.join("file"), b"x").expect("file");
    let link = folder.path().join("link");
    std::os::unix::fs::symlink(&kept, &link).expect("a link");
    RealSystem.remove_dir_all(&link).expect("removed");
    assert!(std::fs::symlink_metadata(&link).is_err());
    assert!(kept.join("file").is_file());
}

#[test]
fn the_fake_removes_a_folder() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.file(Path::new("/app/out/a/b.txt"), b"x")
        .file(Path::new("/app/out2/c.txt"), b"y");
    fake.remove_dir_all(Path::new("/app/out")).expect("removed");
    assert!(!fake.exists(Path::new("/app/out")));
    assert!(!fake.exists(Path::new("/app/out/a/b.txt")));
    assert!(fake.is_file(Path::new("/app/out2/c.txt")));
}

#[test]
fn the_fake_keeps_private_files_apart_and_removes_them() {
    let fake = FakeSystem::new(Os::MacOs);
    let secret = Path::new("/app/.secret");
    fake.write_private(secret, b"x").expect("written");
    assert!(fake.is_private(secret));
    assert_eq!(
        fake.write_private(secret, b"y").expect_err("exists").kind(),
        ErrorKind::AlreadyExists
    );
    fake.write(Path::new("/app/plain"), b"z").expect("written");
    assert!(!fake.is_private(Path::new("/app/plain")));
    fake.remove_file(secret).expect("removed");
    assert!(!fake.exists(secret));
    fake.remove_file(secret).expect("already removed");
}

#[cfg(unix)]
#[test]
fn the_real_port_makes_a_file_for_its_owner_alone() {
    use std::os::unix::fs::PermissionsExt;
    let folder = TempFolder::new("private");
    let file = folder.path().join("secret");
    RealSystem.write_private(&file, b"team").expect("written");
    let mode = std::fs::metadata(&file)
        .expect("exists")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(std::fs::read(&file).expect("read"), b"team");
    assert_eq!(
        RealSystem
            .write_private(&file, b"again")
            .expect_err("exists")
            .kind(),
        ErrorKind::AlreadyExists
    );
    RealSystem.remove_file(&file).expect("removed");
    assert!(!file.exists());
    RealSystem.remove_file(&file).expect("already removed");
}

#[test]
fn the_fake_follows_the_log_then_the_app() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.answer("/usr/bin/log", &["stream"], Captured::exited(0, "", ""));
    fake.answer("/app/hello", &[], Captured::exited(3, "", ""));
    let log = Invocation::new("/usr/bin/log", "/work").arg("stream");
    let app = Invocation::new("/app/hello", "/work");
    let followed = fake.follow(&app, &log).expect("both answered");
    assert_eq!(followed.first, FirstEnd::App);
    assert_eq!(followed.app.code, Some(3));
    assert_eq!(followed.log.code, Some(0));
    assert_eq!(
        fake.recorded(),
        [(RunMode::Followed, log), (RunMode::Followed, app)],
        "the log is started first"
    );
}

#[test]
fn the_fake_ends_with_a_failed_log() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.answer("/usr/bin/log", &[], Captured::exited(2, "", ""));
    fake.answer("/app/hello", &[], Captured::exited(0, "", ""));
    let log = Invocation::new("/usr/bin/log", "/work");
    let app = Invocation::new("/app/hello", "/work");
    assert_eq!(
        fake.follow(&app, &log).expect("both answered").first,
        FirstEnd::Log
    );
}

#[test]
fn the_fake_refuses_an_unsafe_batch_follow() {
    let fake = FakeSystem::new(Os::Windows);
    let batch = Invocation::new("C:\\t\\tool.bat", "C:\\").arg("a&b");
    let app = Invocation::new("C:\\app.exe", "C:\\");
    let error = fake.follow(&app, &batch).expect_err("refused");
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert!(fake.recorded().is_empty());
}

#[test]
fn a_range_of_a_file_is_read() {
    let folder = TempFolder::new("read-at");
    let path = folder.path().join("app");
    let limit = usize::try_from(MAX_READ_BYTES).expect("the limit fits in memory");
    let mut bytes = vec![b'a'; limit + 2];
    bytes.extend(b"end");
    std::fs::write(&path, &bytes).expect("write");
    let mut fake = FakeSystem::new(Os::Linux);
    fake.file(&path, &bytes);
    let systems: [&dyn System; 2] = [&RealSystem, &fake];
    for system in systems {
        assert_eq!(system.file_size(&path).expect("size"), MAX_READ_BYTES + 5);
        let end = system.read_at(&path, MAX_READ_BYTES + 2, 3).expect("read");
        assert_eq!(end, b"end");
        let whole = system.read_at(&path, 0, limit).expect("at the limit");
        assert_eq!(whole, bytes[..limit]);
        assert!(system.read_at(&path, 9, 0).expect("nothing").is_empty());
    }
}

#[test]
fn read_at_refuses_past_the_bound() {
    let folder = TempFolder::new("read-at-bound");
    let path = folder.path().join("app");
    let limit = usize::try_from(MAX_READ_BYTES).expect("the limit fits in memory");
    let bytes = vec![b'a'; limit + 1];
    std::fs::write(&path, &bytes).expect("write");
    let mut fake = FakeSystem::new(Os::Linux);
    fake.folder(folder.path()).file(&path, &bytes);
    let systems: [&dyn System; 2] = [&RealSystem, &fake];
    let missing = folder.path().join("none");
    for system in systems {
        let kind = |path: &Path, offset: u64, length: usize| {
            system
                .read_at(path, offset, length)
                .expect_err("refused")
                .kind()
        };
        assert_eq!(kind(&path, 0, limit + 1), ErrorKind::InvalidInput);
        assert_eq!(kind(&path, 0, usize::MAX), ErrorKind::InvalidInput);
        assert_eq!(kind(&path, MAX_READ_BYTES, 2), ErrorKind::UnexpectedEof);
        assert_eq!(kind(&path, MAX_READ_BYTES + 9, 1), ErrorKind::UnexpectedEof);
        assert_eq!(kind(&missing, 0, 1), ErrorKind::NotFound);
        assert_eq!(kind(folder.path(), 0, 1), ErrorKind::InvalidInput);
        let size = system.file_size(folder.path()).expect_err("a folder");
        assert_eq!(size.kind(), ErrorKind::InvalidInput);
    }
}

#[test]
fn a_copy_makes_a_new_file_only() {
    let folder = TempFolder::new("copy");
    let from = folder.path().join("app");
    let taken = folder.path().join("taken");
    std::fs::write(&from, b"new").expect("write");
    std::fs::write(&taken, b"old").expect("write");
    let mut fake = FakeSystem::new(Os::Linux);
    fake.folder(folder.path())
        .file(&from, b"new")
        .file(&taken, b"old");
    let systems: [&dyn System; 2] = [&RealSystem, &fake];
    for system in systems {
        let to = folder.path().join("copy");
        system.copy_file(&from, &to).expect("copied");
        assert_eq!(system.read(&to).expect("read"), b"new");
        let kind = |from: &Path, to: &Path| {
            let refused = system.copy_file(from, to).expect_err("refused");
            refused.kind()
        };
        assert_eq!(kind(&from, &taken), ErrorKind::AlreadyExists);
        assert_eq!(system.read(&taken).expect("read"), b"old");
        assert_eq!(kind(&from, folder.path()), ErrorKind::AlreadyExists);
        let other = folder.path().join("other");
        assert_eq!(
            kind(&folder.path().join("none"), &other),
            ErrorKind::NotFound
        );
        assert_eq!(kind(folder.path(), &other), ErrorKind::InvalidInput);
        assert!(!system.exists(&other), "nothing is left of a refused copy");
        let no_folder = folder.path().join("no-folder").join("app");
        assert_eq!(kind(&from, &no_folder), ErrorKind::NotFound);
    }
}

/// Unix only, as making a link needs `std::os::unix::fs::symlink`; `CREATE_NEW` holds the rule on
/// Windows.
#[cfg(unix)]
#[test]
fn copy_refuses_a_link_target() {
    let folder = TempFolder::new("copy-link");
    let from = folder.path().join("app");
    std::fs::write(&from, b"new").expect("write");
    let outside = folder.path().join("outside");
    let link = folder.path().join("link");
    std::os::unix::fs::symlink(&outside, &link).expect("a link");
    for target_exists in [false, true] {
        if target_exists {
            std::fs::write(&outside, b"old").expect("write");
        }
        let refused = RealSystem.copy_file(&from, &link).expect_err("refused");
        assert_eq!(refused.kind(), ErrorKind::AlreadyExists);
        assert_eq!(outside.exists(), target_exists);
    }
    assert_eq!(std::fs::read(&outside).expect("read"), b"old");
}

#[test]
fn the_fake_copies_past_no_link() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.executable(Path::new("/a/app"))
        .link(Path::new("/a/link"), Path::new("/b"))
        .dangling(Path::new("/a/gone"));
    for taken in ["/a/link", "/a/gone"] {
        let refused = fake
            .copy_file(Path::new("/a/app"), Path::new(taken))
            .expect_err(taken);
        assert_eq!(refused.kind(), ErrorKind::AlreadyExists, "{taken}");
    }
    fake.copy_file(Path::new("/a/app"), Path::new("/a/copy"))
        .expect("copied");
    assert!(fake.has_executable_bit(Path::new("/a/copy")));
}

/// Unix only, as a file's mode bits are Unix's.
#[cfg(unix)]
#[test]
fn a_copy_keeps_its_run_bit() {
    use std::os::unix::fs::PermissionsExt;
    let folder = TempFolder::new("copy-mode");
    let from = folder.path().join("app");
    let to = folder.path().join("copy");
    std::fs::write(&from, b"#!/bin/sh\n").expect("write");
    std::fs::set_permissions(&from, std::fs::Permissions::from_mode(0o4755)).expect("mode");
    RealSystem.copy_file(&from, &to).expect("copied");
    let mode = to.metadata().expect("copied").permissions().mode();
    assert_eq!(mode & 0o7777, 0o755, "the set-user bit is not copied");
}

#[test]
fn each_work_folder_is_new() {
    let folder = TempFolder::new("work-folder");
    let release = folder.path().join("release");
    let first = RealSystem.make_work_folder(&release).expect("made");
    std::fs::write(first.join("mine"), b"x").expect("write");
    let second = RealSystem.make_work_folder(&release).expect("made");
    assert_ne!(first, second);
    assert_eq!(second.parent(), Some(folder.path()));
    assert_eq!(std::fs::read_dir(&second).expect("a folder").count(), 0);
    assert!(first.join("mine").is_file(), "the first is left alone");
}

#[test]
fn a_folder_with_files_is_not_renamed_over() {
    let folder = TempFolder::new("rename");
    let new = folder.path().join("new");
    let old = folder.path().join("old");
    let mut fake = FakeSystem::new(Os::Linux);
    for path in [&new, &old] {
        std::fs::create_dir(path).expect("a folder");
        std::fs::write(path.join("file"), b"x").expect("write");
        fake.file(&path.join("file"), b"x");
    }
    let systems: [&dyn System; 2] = [&RealSystem, &fake];
    for system in systems {
        assert!(system.rename(&new, &old).is_err());
        assert!(system.is_file(&new.join("file")) && system.is_file(&old.join("file")));
        let other = folder.path().join("other");
        system.rename(&old, &other).expect("moved");
        system.rename(&new, &old).expect("in place");
        assert!(system.is_file(&old.join("file")) && !system.exists(&new));
    }
}

/// Unix only: Windows has no mode bits.
#[cfg(unix)]
#[test]
fn a_shared_mode_is_exact_and_follows_no_link() {
    use super::SharedMode;
    use std::os::unix::fs::PermissionsExt;
    let folder = TempFolder::new("shared-mode");
    let file = folder.path().join("app");
    let inner = folder.path().join("inner");
    std::fs::write(&file, b"x").expect("write");
    std::fs::create_dir(&inner).expect("a folder");
    let mode = |path: &Path| path.metadata().expect("there").permissions().mode() & 0o7777;
    for (path, asked, bits) in [
        (&file, SharedMode::Runs, 0o755),
        (&file, SharedMode::Reads, 0o644),
        (&inner, SharedMode::Runs, 0o755),
    ] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).expect("mode");
        RealSystem.set_mode(path, asked).expect("set");
        assert_eq!(mode(path), bits);
    }
    let link = folder.path().join("link");
    std::os::unix::fs::symlink(&file, &link).expect("a link");
    assert!(RealSystem.set_mode(&link, SharedMode::Runs).is_err());
    assert_eq!(mode(&file), 0o644, "the link's target is left alone");
}

/// Unix only: a named pipe is made with `mkfifo`, and opening one waits for a writer.
#[cfg(unix)]
#[test]
fn a_named_pipe_is_not_read() {
    let folder = TempFolder::new("pipe");
    let pipe = folder.path().join("pipe");
    let made = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .expect("mkfifo runs");
    assert!(made.success());
    let refused = RealSystem.file_size(&pipe).expect_err("refused");
    assert_eq!(refused.kind(), ErrorKind::InvalidInput);
    let to = folder.path().join("copy");
    let refused = RealSystem.copy_file(&pipe, &to).expect_err("refused");
    assert_eq!(refused.kind(), ErrorKind::InvalidInput);
}

/// Names the part this test binary plays when a timed test starts it as the tool.
const TIMED_PART: &str = "FRAMEBIND_CLI_TEST_PART";

/// How long an endless part runs when nothing stops it, and the most a stopped run may take.
const ENDLESS: Duration = Duration::from_secs(40);
const STOPPED_WITHIN: Duration = Duration::from_secs(20);

/// Checks nothing in a usual run: it is the tool the timed tests start, a program every system has.
#[test]
fn the_timed_tool_plays_its_part() {
    let started = Instant::now();
    match std::env::var(TIMED_PART).as_deref() {
        Ok("ends") => {
            println!("to output");
            eprintln!("to error");
            std::process::exit(7);
        }
        Ok("waits") => {
            println!("started");
            std::thread::sleep(ENDLESS);
        }
        Ok("talks") => {
            while started.elapsed() < ENDLESS {
                println!("again");
            }
        }
        _ => {}
    }
}

/// Runs this test binary as the tool that plays `part`: the result, and every line it printed.
fn run_part(part: &str, limit_ms: u32) -> (std::io::Result<Status>, Vec<String>) {
    let folder = TempFolder::new("timed");
    let invocation = Invocation::new(this_test_binary(), folder.path())
        .args([
            "--exact",
            "system::tests::the_timed_tool_plays_its_part",
            "--nocapture",
        ])
        .set(TIMED_PART, part);
    let mut lines = Vec::new();
    let result = RealSystem.run_lines_within(&invocation, Some(limit_ms), &mut |line| {
        lines.push(line.to_owned());
    });
    (result, lines)
}

#[test]
fn a_timed_run_hands_over_both_outputs() {
    let (result, lines) = run_part("ends", MAX_CHECK_RUN_MS);
    assert_eq!(result.expect("ended").code, Some(7));
    // The test harness prints on the same line before the part does.
    assert!(lines.iter().any(|line| line.ends_with("to output")));
    assert!(lines.iter().any(|line| line.ends_with("to error")));
}

#[test]
fn a_run_past_its_deadline_is_stopped() {
    for part in ["waits", "talks"] {
        let started = Instant::now();
        let (result, lines) = run_part(part, 2_000);
        assert_eq!(
            result.expect_err(part).kind(),
            ErrorKind::TimedOut,
            "{part}"
        );
        assert!(started.elapsed() < STOPPED_WITHIN, "{part} was not stopped");
        assert!(!lines.is_empty(), "{part}: its lines came before the end");
    }
}

/// Unix only: a run with no limit ends with its process, and its lines come as they are printed.
#[cfg(unix)]
#[test]
fn a_run_without_a_limit_ends_by_itself() {
    let started = Instant::now();
    let script = "echo first; sleep 2; echo last >&2; exit 5";
    let invocation = Invocation::new("/bin/sh", "/").args(["-c", script]);
    let mut lines = Vec::new();
    let result = RealSystem.run_lines_within(&invocation, None, &mut |line| {
        lines.push((line.to_owned(), started.elapsed()));
    });
    assert_eq!(result.expect("ended").code, Some(5));
    let texts: Vec<&str> = lines.iter().map(|(line, _)| line.as_str()).collect();
    assert_eq!(texts, ["first", "last"]);
    assert!(lines[0].1 < lines[1].1, "the first line waited for the end");
    assert!(
        lines[0].1 < Duration::from_millis(1_900),
        "{:?}",
        lines[0].1
    );
}

/// Unix only: the shell closes both outputs and runs on.
#[cfg(unix)]
#[test]
fn a_silent_run_is_stopped_too() {
    let started = Instant::now();
    let invocation =
        Invocation::new("/bin/sh", "/").args(["-c", "exec sleep 40 >/dev/null 2>/dev/null"]);
    let result = RealSystem.run_lines_within(&invocation, Some(200), &mut |_| {});
    assert_eq!(result.expect_err("stopped").kind(), ErrorKind::TimedOut);
    assert!(started.elapsed() < STOPPED_WITHIN);
}

#[test]
fn the_fake_stops_an_endless_run() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.answer(
        "/a/app",
        &["--check"],
        Captured::exited(0, "one\n", "two\n"),
    );
    let invocation = Invocation::new("/a/app", "/a").arg("--check");
    let run = |fake: &FakeSystem| {
        let mut lines = Vec::new();
        let result = fake.run_lines_within(&invocation, Some(MAX_CHECK_RUN_MS), &mut |line| {
            lines.push(line.to_owned());
        });
        assert_eq!(lines, ["one", "two"]);
        result
    };
    assert!(run(&fake).expect("ended").succeeded());
    fake.endless("/a/app", &["--check"]);
    assert_eq!(run(&fake).expect_err("stopped").kind(), ErrorKind::TimedOut);
    assert_eq!(fake.recorded()[0].0, RunMode::LinesWithin(Some(20_000)));
}

#[test]
fn a_timed_unsafe_batch_run_never_starts() {
    let batch = Invocation::new(r"C:\t\tool.bat", r"C:\").arg("a&b");
    let fake = FakeSystem::new(Os::Windows);
    let systems: [&dyn System; 2] = [&RealSystem, &fake];
    for system in systems {
        let refused = system.run_lines_within(&batch, Some(1), &mut |_| {});
        assert_eq!(
            refused.expect_err("refused").kind(),
            ErrorKind::InvalidInput
        );
    }
}

/// Unix only: the shell leaves a child behind that holds its output open.
#[cfg(unix)]
#[test]
fn a_run_ends_with_its_own_process() {
    let run = |script: &str| {
        let started = Instant::now();
        let mut lines = Vec::new();
        let status = RealSystem
            .run_lines_within(
                &Invocation::new("/bin/sh", "/").args(["-c", script]),
                Some(5_000),
                &mut |line| lines.push(line.to_owned()),
            )
            .expect("the shell ended");
        assert!(started.elapsed() < Duration::from_secs(4));
        (status.code, lines)
    };
    let (code, lines) = run("sleep 10 & echo presented=1; echo late >&2; exit 7");
    assert_eq!(code, Some(7));
    assert!(lines.contains(&"presented=1".to_owned()), "{lines:?}");
    assert!(lines.contains(&"late".to_owned()), "{lines:?}");
    // The child left behind prints without end: its lines end the run no later.
    let (code, lines) = run("echo first; { yes | head -n 9000000; } & exit 3");
    assert_eq!(code, Some(3));
    assert_eq!(lines[0], "first");
    assert!(lines.len() < 9_000_000);
}

/// Unix only: the tool writes its process id to a pipe, which holds it until the test has read it.
#[cfg(unix)]
#[test]
fn a_thread_that_cannot_start_stops_the_tool() {
    let folder = TempFolder::new("no-thread");
    let pipe = folder.path().join("id");
    let made = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .expect("mkfifo runs");
    assert!(made.success());
    let mut tool = std::process::Command::new("/bin/sh");
    tool.args(["-c", "echo $$ > \"$0\"; exec sleep 40"])
        .arg(&pipe);
    let id = std::cell::RefCell::new(String::new());
    let started = Instant::now();
    let limit = Some(Duration::from_secs(30));
    let refused = super::deadline::run_lines_with(tool, limit, &mut |_| {}, &|_work| {
        *id.borrow_mut() = std::fs::read_to_string(&pipe).expect("the process id");
        Err(ErrorKind::WouldBlock.into())
    });
    assert_eq!(
        refused.expect_err("no thread").kind(),
        ErrorKind::WouldBlock
    );
    assert!(started.elapsed() < STOPPED_WITHIN);
    let id = super::follow::process_id::ProcessId::parse(&id.borrow()).expect("a process id");
    let asked = std::process::Command::new("/bin/kill")
        .args(["-0", &id.process()])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("kill runs");
    assert!(!asked.success(), "the tool was left running");
}

/// Unix only, as making a link needs `std::os::unix::fs::symlink`.
#[cfg(unix)]
#[test]
fn a_linked_source_is_not_read() {
    let folder = TempFolder::new("source-link");
    let target = folder.path().join("target");
    let link = folder.path().join("link");
    std::fs::write(&target, b"x").expect("write");
    std::os::unix::fs::symlink(&target, &link).expect("a link");
    let mut fake = FakeSystem::new(Os::Linux);
    fake.folder(folder.path()).link(&link, &target);
    let to = folder.path().join("copy");
    let systems: [&dyn System; 2] = [&RealSystem, &fake];
    for system in systems {
        for refused in [
            system.file_size(&link).map(drop),
            system.read_at(&link, 0, 1).map(drop),
            system.copy_file(&link, &to),
        ] {
            assert_eq!(
                refused.expect_err("refused").kind(),
                ErrorKind::InvalidInput
            );
        }
        assert!(!system.exists(&to));
    }
}

#[test]
fn a_source_that_changes_is_refused() {
    let copied = |mut source: &[u8], length: u64| {
        let mut copy = Vec::new();
        let result = super::real::copy_length(&mut source, &mut copy, length);
        (result.map_err(|error| error.kind()), copy)
    };
    assert_eq!(copied(b"1234", 4), (Ok(()), b"1234".to_vec()));
    assert_eq!(copied(b"", 0), (Ok(()), Vec::new()));
    let (shorter, _) = copied(b"123", 4);
    assert_eq!(shorter, Err(ErrorKind::InvalidData));
    let (longer, copy) = copied(b"123456", 4);
    assert_eq!(longer, Err(ErrorKind::InvalidData));
    assert_eq!(copy, b"1234", "never more than its first length");
}
