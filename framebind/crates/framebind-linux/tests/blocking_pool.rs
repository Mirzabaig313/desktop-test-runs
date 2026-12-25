//! The `blocking` pool's idle thread ends (`src/dbus/portal.rs`): `zbus` connects the D-Bus socket
//! through `blocking::unblock`, and a pool thread that stays alive wakes every 500 ms for the app's
//! whole life. `blocking` 1.7.0 keeps it; 1.6.2, the version the workspace pins, ends it after
//! 500 ms idle. A binary of its own, so no other test's pool threads are counted.
#![cfg(target_os = "linux")]

use std::time::{Duration, Instant};

/// The hang guard (guideline 66): 1.6.2 ends the thread about 500 ms after its job.
const DEADLINE: Duration = Duration::from_secs(5);

/// The names of this process's `blocking-*` threads, from `/proc/self/task/*/comm`.
fn blocking_threads() -> Vec<String> {
    let tasks = std::fs::read_dir("/proc/self/task").expect("/proc/self/task is readable");
    tasks
        .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("comm")).ok())
        .map(|comm| comm.trim_end().to_owned())
        .filter(|comm| comm.starts_with("blocking-"))
        .collect()
}

#[test]
fn the_pool_thread_ends_when_idle() {
    let answer = futures_lite::future::block_on(blocking::unblock(|| 7));
    assert_eq!(answer, 7);
    assert!(
        !blocking_threads().is_empty(),
        "the job ran on a `blocking-*` thread"
    );

    let start = Instant::now();
    loop {
        let alive = blocking_threads();
        if alive.is_empty() {
            return;
        }
        assert!(
            start.elapsed() < DEADLINE,
            "still alive after {DEADLINE:?}: {alive:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}
