//! A process that ends inside a put, and two that put at once. Each child process is this test
//! binary, told by a variable to run one test and there to play the child.

use std::env;
use std::process::Command;
use std::time::Instant;

use super::*;
use crate::tests::notes::note;

/// Set for a child: what it does.
const ROLE: &str = "FRAMEBIND_STORE_TEST_ROLE";
/// Set for a child: the folder that the app's own lies in.
const BASE: &str = "FRAMEBIND_STORE_TEST_BASE";
/// The exit code of a child that ended itself where it was told to.
const ENDED_AT_THE_STEP: i32 = 77;
/// The exit code of a child that did not come to its end.
const HUNG: i32 = 78;
/// Only a hang ends a child after this time.
const HANG: Duration = Duration::from_secs(120);

const STEPS: [Step; 6] = [
    Step::MakeFolder,
    Step::Created,
    Step::Written,
    Step::Synced,
    Step::Rename,
    Step::Renamed,
];

/// A child that runs the test `name` of this module in `role`.
fn child(name: &str, role: &str, base: &Path) -> Command {
    let mut command = Command::new(env::current_exe().expect("the test binary"));
    command
        .args(["--exact", "--nocapture"])
        .arg(format!("blob_files::tests::processes::{name}"))
        .env(ROLE, role)
        .env(BASE, base);
    command
}

/// The role and the folder, in a child.
fn child_role() -> Option<(String, PathBuf)> {
    let role = env::var(ROLE).ok()?;
    thread::spawn(|| {
        thread::sleep(HANG);
        process::exit(HUNG);
    });
    Some((
        role,
        env::var_os(BASE).expect("a child has a folder").into(),
    ))
}

/// The child's part: puts [`NEW`] and ends the process at `step`, with no destructor run, as a kill
/// would.
fn end_inside_a_put(base: &Path, step: &str) -> ! {
    let step = STEPS.into_iter().find(|s| format!("{s:?}") == step);
    let step = step.expect("a known step");
    let mut files = files(base);
    files.on_step(move |reached| {
        if reached == step {
            process::exit(ENDED_AT_THE_STEP);
        }
        Ok(())
    });
    let done = files.replace("token", NEW);
    unreachable!("the put went on: {done:?}");
}

#[test]
fn a_killed_put_keeps_one_value() {
    if let Some((step, base)) = child_role() {
        end_inside_a_put(&base, &step);
    }
    for step in STEPS {
        for old in [None, Some(OLD)] {
            let base = TemporaryFolder::new();
            if let Some(old) = old {
                files(&base).replace("token", old).expect("a put");
            }
            let output = child("a_killed_put_keeps_one_value", &format!("{step:?}"), &base)
                .output()
                .expect("the child runs");
            assert_eq!(output.status.code(), Some(ENDED_AT_THE_STEP), "{step:?}");

            let is_done = step == Step::Renamed;
            let is_begun = ![Step::MakeFolder, Step::Renamed].contains(&step);
            let whole = if is_done { Some(NEW) } else { old };
            let left = names_in(&made(&base)).len();
            let expected = usize::from(whole.is_some()) + usize::from(is_begun);
            assert_eq!(left, expected, "{step:?}: the files that are left");

            // The next run reads it whole, takes the rest away, and its put works.
            let files = files(&base);
            assert_eq!(
                read(&files, "token"),
                Ok(whole.map(<[u8]>::to_vec)),
                "{step:?}"
            );
            let left = names_in(&made(&base)).len();
            assert_eq!(left, usize::from(whole.is_some()), "{step:?}");
            assert_eq!(files.replace("token", OLD), Ok(()), "{step:?}");
            assert_eq!(read(&files, "token"), found(OLD), "{step:?}");
        }
    }
}

/// How often each of the two processes puts.
const PUTS: usize = 100;

/// A file that names its writer in each byte.
fn written_by(writer: u8) -> Vec<u8> {
    let mut file = vec![writer; 8_192];
    file[..2].copy_from_slice(&[1, 1]);
    file
}

/// Whether `file` is all of one writer's.
fn is_whole(file: &[u8]) -> bool {
    b"ab".iter().any(|writer| written_by(*writer) == file)
}

/// Waits until the file `path` is there.
fn wait_for(path: &Path) {
    let begun = Instant::now();
    while !path.exists() {
        assert!(begun.elapsed() < HANG, "the other process does not come");
        thread::yield_now();
    }
}

/// The file whose presence lets both children go.
const GO: &str = "go";

/// The child's part: says that it is there and waits for the other, then puts [`PUTS`] times and
/// reads after each. A new store each time is one more first call, which sweeps while the other
/// process writes. It leaves how many of its puts were refused in the file `refused-<writer>`.
fn put_again_and_again(base: &Path, writer: &str) {
    fs::write(base.join(format!("ready-{writer}")), b"").expect("written");
    wait_for(&base.join(GO));
    let file = written_by(writer.as_bytes()[0]);
    let mut refused = 0;
    for _ in 0..PUTS {
        let files = files(base);
        match files.replace("token", &file) {
            Ok(()) => {}
            // The other process swept the file away twice, or held the old one all the time.
            Err(ErrorCode::Io) => refused += 1,
            Err(other) => panic!("a put is {other:?}"),
        }
        let there = read(&files, "token").expect("it is read");
        assert!(is_whole(&there.expect("a put never leaves nothing")));
    }
    let refused = refused.to_string();
    fs::write(base.join(format!("refused-{writer}")), refused).expect("written");
}

#[test]
fn two_processes_leave_a_whole_file() {
    if let Some((writer, base)) = child_role() {
        return put_again_and_again(&base, &writer);
    }
    let base = TemporaryFolder::new();
    let first = files(&base).replace("token", &written_by(b'a'));
    assert_eq!(first, Ok(()));
    // What a child prints is kept apart from this test's own.
    let run = |writer| child("two_processes_leave_a_whole_file", writer, &base).output();
    thread::scope(|scope| {
        let children = ["a", "b"].map(|writer| scope.spawn(move || run(writer)));
        for writer in ["a", "b"] {
            wait_for(&base.join(format!("ready-{writer}")));
        }
        fs::write(base.join(GO), b"").expect("written");
        for child in children {
            let output = child.join().expect("no panic").expect("the child runs");
            assert!(output.status.success(), "{output:?}");
        }
    });
    let refused = ["a", "b"].map(|writer| {
        fs::read_to_string(base.join(format!("refused-{writer}"))).expect("the child's count")
    });
    note(&format!("puts={PUTS} of each process, refused {refused:?}"));
    let files = files(&base);
    let left = read(&files, "token").expect("read").expect("there");
    assert!(is_whole(&left));
    assert_eq!(names_in(&made(&base)), ["s-token.blob"]);
}

/// How often the one process puts while the other sweeps, and how long at most.
const PUTS_BESIDE_SWEEPS: u32 = if cfg!(windows) { 5_000 } else { 300 };
const MAX_BESIDE_SWEEPS: Duration = Duration::from_secs(90);

/// The files that say that the child sweeps, and that it is to stop.
const SWEEPS: &str = "sweeps";
const STOP: &str = "stop";

/// The child's part: sweeps the folder until it is told to stop.
fn sweep_until_stopped(base: &Path) {
    let folder = made(base);
    fs::write(base.join(SWEEPS), b"").expect("written");
    while !base.join(STOP).exists() {
        assert!(sweep(&folder), "the folder is there");
    }
}

/// A file that no other put wrote.
fn numbered(number: u32) -> Vec<u8> {
    [&[1, 1], number.to_le_bytes().as_slice()].concat()
}

#[test]
fn a_sweep_beside_puts_takes_no_secret() {
    if let Some((_, base)) = child_role() {
        return sweep_until_stopped(&base);
    }
    let base = TemporaryFolder::new();
    made(&base);
    let files = files(&base);
    let (mut puts, mut refused, mut last) = (0, 0, None);
    let mut command = child("a_sweep_beside_puts_takes_no_secret", "sweep", &base);
    thread::scope(|scope| {
        let sweeping = scope.spawn(move || command.output());
        wait_for(&base.join(SWEEPS));
        let begun = Instant::now();
        while puts < PUTS_BESIDE_SWEEPS && begun.elapsed() < MAX_BESIDE_SWEEPS {
            puts += 1;
            match files.replace("token", &numbered(puts)) {
                Ok(()) => last = Some(numbered(puts)),
                Err(ErrorCode::Io) => refused += 1,
                Err(other) => panic!("a put is {other:?}"),
            }
            assert_eq!(read(&files, "token"), Ok(last.clone()), "put {puts}");
        }
        assert!(!sweeping.is_finished(), "it swept beside every put");
        fs::write(base.join(STOP), b"").expect("written");
        let output = sweeping.join().expect("no panic").expect("the child runs");
        assert!(output.status.success(), "{output:?}");
    });
    note(&format!(
        "beside a sweep: puts={puts}, refused={refused}, lost=0"
    ));
    // On other systems the stand-in's file can be taken away while it is written.
    assert!(!cfg!(windows) || refused == 0, "{refused} refused");
}
