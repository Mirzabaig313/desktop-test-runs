//! Saves of processes that end in the middle, and of two processes at once. Each child process is
//! this test binary, told by a variable to run one test and there to play the child.

use std::env;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{self, Command, Stdio};

use super::*;
use crate::test_support::names_in;

/// Set for a child: what it does.
const ROLE: &str = "FRAMEBIND_SETTINGS_TEST_ROLE";
/// Set for a child: the settings' folder.
const FOLDER: &str = "FRAMEBIND_SETTINGS_TEST_FOLDER";
/// The exit code of a child that ended itself where it was told to.
const ENDED_AT_THE_STEP: i32 = 77;
/// The exit code of a child that did not come to its end.
const HUNG: i32 = 78;

const STEPS: [Step; 4] = [Step::Created, Step::Written, Step::Synced, Step::Renamed];

/// A child that runs the test `name` of this module in `role`.
fn child(name: &str, role: impl AsRef<OsStr>, folder: &Path) -> Command {
    let mut command = Command::new(env::current_exe().expect("the test binary"));
    command
        .args(["--exact", "--nocapture"])
        .arg(format!("settings::tests::processes::{name}"))
        .env(ROLE, role)
        .env(FOLDER, folder);
    command
}

/// The role and the folder, in a child. A child ends by itself after [`HANG`], so each wait of
/// the parent for a child or for its output has that bound.
fn child_role() -> Option<(String, PathBuf)> {
    let role = env::var(ROLE).ok()?;
    thread::spawn(|| {
        thread::sleep(HANG);
        process::exit(HUNG);
    });
    let folder = env::var_os(FOLDER).expect("a child has a folder");
    Some((role, folder.into()))
}

/// The child's part: changes `n` from 1 to 2 and ends the process at `step` of the save, with no
/// destructor run, as a kill would.
fn end_inside_a_save(folder: &Path, step: &str) -> ! {
    let settings = Settings::open_in(folder, "app").expect("the old file");
    let step = STEPS.into_iter().find(|s| format!("{s:?}") == step);
    let step = step.expect("a known step");
    settings.shared.file.on_step(move |reached| {
        if reached == step {
            process::exit(ENDED_AT_THE_STEP);
        }
        Ok(())
    });
    settings.set_i64("n", 2).expect("room");
    let flushed = settings.flush();
    unreachable!("the save went on: {flushed:?}");
}

#[test]
fn a_kill_between_write_and_rename_keeps_the_old_file() {
    if let Some((step, folder)) = child_role() {
        end_inside_a_save(&folder, &step);
    }
    for step in STEPS {
        let folder = TemporaryFolder::new();
        let old = opened(&folder);
        old.set_i64("n", 1).expect("room");
        flush(&old).expect("a save");
        join_savers(&old);
        drop(old);

        let name = "a_kill_between_write_and_rename_keeps_the_old_file";
        let output = child(name, format!("{step:?}"), &folder).output();
        let code = output.expect("the child runs").status.code();
        assert_eq!(code, Some(ENDED_AT_THE_STEP), "{step:?}");

        let renamed = step == Step::Renamed;
        let left = names_in(&folder).len();
        assert_eq!(left, if renamed { 1 } else { 2 }, "{step:?}");
        let settings = opened(&folder);
        let whole = if renamed { 2 } else { 1 };
        assert_eq!(settings.i64("n"), Some(whole), "{step:?}");
        assert_eq!(names_in(&folder), ["app.settings"], "{step:?}");
        settings.set_i64("n", 3).expect("room");
        assert_eq!(flush(&settings), Ok(()), "{step:?}");
        join_savers(&settings);
        assert_eq!(on_disk(&folder).i64("n"), Some(3), "{step:?}");
    }
}

/// How often each of the two processes saves. A sync on Apple systems waits for the drive itself,
/// 200 ms on one Mac's virtual disk, and a save syncs twice.
const SAVES: i64 = if cfg!(target_vendor = "apple") {
    10
} else {
    50
};
/// How many keys each save fills with its writer's name and number.
const KEYS: usize = 100;

/// The child's part: waits for a line, then saves `SAVES` times the settings that name `writer`.
fn save_again_and_again(folder: &Path, writer: &str) {
    let settings = Settings::open_in(folder, "app").expect("no file yet");
    println!("ready");
    io::stdout().flush().expect("the parent reads");
    let mut line = String::new();
    io::stdin().read_line(&mut line).expect("the parent writes");
    for number in 0..SAVES {
        for key in 0..KEYS {
            let text = format!("{writer}-{number}");
            settings.set_text(&format!("k{key}"), &text).expect("room");
        }
        let flushed = settings.flush();
        // Windows refuses a rename while another process holds the file open.
        assert!(cfg!(windows) || flushed.is_ok(), "{flushed:?}");
    }
}

/// The parent's check: no key of one process stands beside a key of the other.
fn check_one_writer(settings: &Settings) {
    let texts: Vec<String> = (0..KEYS)
        .filter_map(|key| settings.text(&format!("k{key}")))
        .collect();
    let writer = |text: &String| text.split_once('-').map(|(name, _)| name.to_owned());
    let first = texts.first().and_then(writer);
    assert!(texts.iter().all(|text| writer(text) == first));
}

#[test]
fn two_processes_leave_a_whole_file() {
    if let Some((writer, folder)) = child_role() {
        return save_again_and_again(&folder, &writer);
    }
    let folder = TemporaryFolder::new();
    let mut children = ["one", "two"].map(|writer| {
        child("two_processes_leave_a_whole_file", writer, &folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the child runs")
    });
    let outputs = children.each_mut().map(|child| {
        let mut output = BufReader::new(child.stdout.take().expect("a pipe"));
        let mut line = String::new();
        while !line.contains("ready") {
            line.clear();
            let read = output.read_line(&mut line).expect("the child writes");
            assert_ne!(read, 0, "the child ended early");
        }
        output
    });
    for child in &mut children {
        let mut input = child.stdin.take().expect("a pipe");
        input.write_all(b"go\n").expect("the child reads");
    }
    // The file is read while both write it. This reads as an open does, but takes no temporary
    // file away: that is another test's.
    let file = SettingsFile::new(&folder, "app").expect("a good name");
    while children
        .iter_mut()
        .any(|c| c.try_wait().expect("a child").is_none())
    {
        let read = file.read().map(|entries| entries.len());
        assert!(cfg!(windows) || read.is_ok(), "{read:?}");
    }
    drop(outputs);
    for mut child in children {
        assert!(child.wait().expect("a child").success());
    }
    let settings = opened(&folder);
    assert_eq!(settings.shared.counts(), (KEYS, 0));
    check_one_writer(&settings);
    assert_eq!(names_in(&folder), ["app.settings"]);
}
