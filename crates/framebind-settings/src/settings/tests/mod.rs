//! [`Settings`]: opening, changes in memory, and when the file is written. The bytes and the disk
//! have tests of their own (`format/tests.rs`, `folder/tests.rs`).

mod app;
mod processes;

use std::fs;
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use super::*;
use crate::folder::Step;
use crate::test_support::{EMPTY_FILE, HANG, ON_FILE, TemporaryFolder, within};

/// Waits until every saver that was started has ended, and says how many there were.
fn join_savers(settings: &Settings) -> usize {
    let mut joined = 0;
    loop {
        let saver = settings.shared.seams.savers.lock().expect("no panic").pop();
        let Some(saver) = saver else {
            return joined;
        };
        let ended = within("a saver", move || saver.join().is_ok());
        assert!(ended, "the saver does not panic");
        joined += 1;
    }
}

/// [`Settings::flush`] on a worker thread, as an app calls it.
fn flush(settings: &Settings) -> Result<(), SettingsError> {
    let settings = settings.clone();
    within("a flush", move || settings.flush())
}

/// Counts the files that `settings` writes from now on.
fn count_writes(settings: &Settings) -> Arc<AtomicUsize> {
    let writes = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&writes);
    settings.shared.file.on_step(move |step| {
        if step == Step::Renamed {
            count.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    });
    writes
}

/// The writes of one file, each held before its rename until the test lets it go.
struct HeldWrites {
    reached: Receiver<()>,
    lets_go: Sender<()>,
    /// Set when a write waited for [`HANG`]: the test did not come to let it go.
    waited_too_long: Arc<AtomicBool>,
}

fn hold_writes(settings: &Settings) -> HeldWrites {
    let (reached, hears) = channel();
    let (lets_go, waits) = channel();
    let waits = Mutex::new(waits);
    let waited_too_long = Arc::new(AtomicBool::new(false));
    let too_long = Arc::clone(&waited_too_long);
    settings.shared.file.on_step(move |step| {
        if step == Step::Synced {
            let _ = reached.send(());
            if waits.lock().expect("no panic").recv_timeout(HANG).is_err() {
                too_long.store(true, Ordering::SeqCst);
            }
        }
        Ok(())
    });
    HeldWrites {
        reached: hears,
        lets_go,
        waited_too_long,
    }
}

impl HeldWrites {
    /// Waits until a write is held.
    fn reach(&self) {
        self.reached.recv_timeout(HANG).expect("a write comes");
    }

    /// Lets the write go that is held, or the next one. Fails when the one held did not wait for
    /// this: then what the test did since [`reach`](Self::reach) waited for the write.
    fn let_go(&self) {
        let too_long = self.waited_too_long.load(Ordering::SeqCst);
        assert!(!too_long, "the test waited for the write it holds");
        self.lets_go.send(()).expect("the hook is there");
    }

    /// How many writes came that [`reach`](Self::reach) did not hear of.
    fn unheard(&self) -> usize {
        self.reached.try_iter().count()
    }
}

/// Makes every write fail, and hands on the waits before the tries again, which take no time.
fn fail_writes(settings: &Settings) -> Receiver<Duration> {
    let (pauses, paused) = channel();
    *settings.shared.seams.on_pause.lock().expect("no panic") = Some(Box::new(move |delay| {
        let _ = pauses.send(delay);
    }));
    settings
        .shared
        .file
        .on_step(|_| Err(io::Error::other("a test refuses the write")));
    paused
}

fn write_again(settings: &Settings) {
    settings.shared.file.on_step(|_| Ok(()));
}

fn opened(folder: &Path) -> Settings {
    Settings::open_in(folder, "app").expect("the file is whole")
}

/// What the file on disk holds, whatever is open in this process.
fn on_disk(folder: &Path) -> Settings {
    let file = SettingsFile::new(folder, "app").expect("a good name");
    let entries = file.read().expect("the file is whole");
    Settings {
        shared: Arc::new(Shared::saved(file, entries)),
        ui_thread: None,
    }
}

#[test]
fn every_type_is_there_after_a_reopen() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    settings.set_bool("dark", true).expect("room");
    settings.set_i64("count", i64::MIN).expect("room");
    settings.set_f64("scale", 0.1).expect("room");
    settings
        .set_text("name", "Zo\u{eb} \u{1f600}")
        .expect("room");
    settings.set_text("empty", "").expect("room");
    assert_eq!(flush(&settings), Ok(()));
    let read = on_disk(&folder);
    assert_eq!(read.bool("dark"), Some(true));
    assert_eq!(read.i64("count"), Some(i64::MIN));
    assert_eq!(read.f64("scale"), Some(0.1));
    assert_eq!(read.text("name").as_deref(), Some("Zo\u{eb} \u{1f600}"));
    assert_eq!(read.text("empty").as_deref(), Some(""));
    assert_eq!(read.bool("name"), None, "another type");
    assert_eq!(read.i64("scale"), None, "another type");
    assert_eq!(read.text("missing"), None);
    join_savers(&settings);
}

#[test]
fn an_empty_file_opens_empty() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    settings.set_bool("on", true).expect("room");
    settings.clear();
    assert_eq!(flush(&settings), Ok(()));
    join_savers(&settings);
    let file = fs::read(folder.join("app.settings")).expect("the file");
    assert_eq!(file, EMPTY_FILE, "a version and no entry");
    assert_eq!(on_disk(&folder).shared.counts(), (0, 0));
}

#[test]
fn flush_replaces_the_file_whole() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    settings.set_text("long", &"a".repeat(4_000)).expect("room");
    assert_eq!(flush(&settings), Ok(()));
    settings.remove("long").expect("a good key");
    settings.set_bool("on", true).expect("room");
    assert_eq!(flush(&settings), Ok(()));
    let file = fs::read(folder.join("app.settings")).expect("the file");
    assert_eq!(file, ON_FILE);
    join_savers(&settings);
}

#[test]
fn a_change_is_saved_by_itself() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let writes = count_writes(&settings);
    settings.set_bool("on", true).expect("room");
    assert_eq!(join_savers(&settings), 1);
    assert_eq!(writes.load(Ordering::Relaxed), 1);
    assert_eq!(on_disk(&folder).bool("on"), Some(true));
    assert_eq!(settings.shared.counts(), (1, 0));
    // The saver ended; the next change has one of its own.
    settings.set_bool("on", false).expect("room");
    assert_eq!(join_savers(&settings), 1);
    assert_eq!(writes.load(Ordering::Relaxed), 2);
    assert_eq!(on_disk(&folder).bool("on"), Some(false));
}

#[test]
fn an_unchanged_value_saves_nothing() {
    let folder = TemporaryFolder::new();
    fs::write(folder.join("app.settings"), ON_FILE).expect("a file");
    let settings = opened(&folder);
    let writes = count_writes(&settings);
    settings.set_bool("on", true).expect("room");
    settings.remove("missing").expect("a good key");
    assert_eq!(settings.set_bool("BAD", true), Err(SettingsError::BadKey));
    assert_eq!(settings.remove("BAD"), Err(SettingsError::BadKey));
    assert_eq!(flush(&settings), Ok(()));
    assert_eq!(join_savers(&settings), 0);
    assert_eq!(writes.load(Ordering::Relaxed), 0);
}

#[test]
fn changes_during_a_save_save_again() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let held = hold_writes(&settings);
    settings.set_i64("n", 1).expect("room");
    held.reach();
    settings.set_i64("n", 2).expect("room");
    settings.set_i64("n", 3).expect("room");
    held.let_go();
    held.reach();
    held.let_go();
    assert_eq!(join_savers(&settings), 1, "one saver did both");
    assert_eq!(held.unheard(), 0, "two writes in all");
    assert_eq!(on_disk(&folder).i64("n"), Some(3));
}

#[test]
fn ten_changes_queue_at_most_one_save() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let held = hold_writes(&settings);
    settings.set_i64("n", 0).expect("room");
    held.reach();
    for number in 1..=10 {
        settings.set_i64("n", number).expect("room");
    }
    assert_eq!(settings.shared.counts(), (1, 11));
    held.let_go();
    held.let_go();
    assert_eq!(join_savers(&settings), 1);
    assert_eq!(held.unheard(), 1, "one write for the ten");
    assert_eq!(on_disk(&folder).i64("n"), Some(10));
}

#[test]
fn a_save_never_runs_twice_at_once() {
    // A sync on Apple systems waits for the drive itself.
    const CHANGES: i64 = if cfg!(target_vendor = "apple") { 5 } else { 20 };
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let (running, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (now, max) = (Arc::clone(&running), Arc::clone(&most));
    settings.shared.file.on_step(move |step| {
        match step {
            Step::Created => {
                max.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            }
            Step::Renamed => {
                now.fetch_sub(1, Ordering::SeqCst);
            }
            _ => thread::yield_now(),
        }
        Ok(())
    });
    let workers = [0, 1, 2, 3].map(|worker| {
        let settings = settings.clone();
        thread::spawn(move || {
            for number in 0..CHANGES {
                let key = format!("worker{worker}");
                settings.set_i64(&key, number).expect("room");
                assert_eq!(settings.flush(), Ok(()));
            }
        })
    });
    for worker in workers {
        assert!(within("a worker", move || worker.join().is_ok()));
    }
    join_savers(&settings);
    assert_eq!(most.load(Ordering::SeqCst), 1);
    let read = on_disk(&folder);
    for worker in 0..4 {
        assert_eq!(read.i64(&format!("worker{worker}")), Some(CHANGES - 1));
    }
}

/// Starts a flush on a thread of its own, returns once it waits, and hands on its answer.
fn start_flush_and_wait(settings: &Settings) -> Receiver<Result<(), SettingsError>> {
    let (waits, hears) = channel();
    *settings.shared.seams.flush_waits.lock().expect("no panic") = Some(waits);
    let (answers, answer) = channel();
    let flushing = settings.clone();
    thread::spawn(move || answers.send(flushing.flush()));
    hears
        .recv_timeout(HANG)
        .expect("the flush comes to its wait");
    // The flush said so under the state's lock, which it lets go only by waiting.
    settings.shared.counts();
    answer
}

#[test]
fn flush_waits_for_the_save_that_runs() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let held = hold_writes(&settings);
    settings.set_i64("n", 1).expect("room");
    held.reach();
    let flushed = start_flush_and_wait(&settings);
    assert!(flushed.try_recv().is_err(), "nothing let the write go");
    held.let_go();
    assert_eq!(flushed.recv_timeout(HANG), Ok(Ok(())));
    assert_eq!(on_disk(&folder).i64("n"), Some(1));
    join_savers(&settings);
    assert_eq!(held.unheard(), 0, "the flush wrote nothing itself");
}

#[test]
fn a_failed_save_is_kept_as_last_error() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    assert_eq!(settings.last_error(), None);
    let _pauses = fail_writes(&settings);
    settings
        .set_bool("on", true)
        .expect("a change in memory works");
    assert_eq!(join_savers(&settings), 1, "the saver ends after a failure");
    assert_eq!(settings.last_error(), Some(SettingsError::Io));
    assert_eq!(settings.shared.counts(), (1, 1), "the change waits");
    assert_eq!(settings.bool("on"), Some(true));
    assert_eq!(flush(&settings), Err(SettingsError::Io));
    assert_eq!(join_savers(&settings), 1, "the flush's own");

    write_again(&settings);
    settings.set_bool("more", true).expect("room");
    assert_eq!(join_savers(&settings), 1);
    assert_eq!(settings.last_error(), None);
    let read = on_disk(&folder);
    assert_eq!(
        (read.bool("on"), read.bool("more")),
        (Some(true), Some(true))
    );
}

#[test]
fn a_refused_thread_leaves_the_change() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    settings
        .shared
        .seams
        .refuse_threads
        .store(true, Ordering::Relaxed);
    settings
        .set_bool("on", true)
        .expect("a change in memory works");
    assert_eq!(settings.last_error(), Some(SettingsError::Io));
    assert_eq!(settings.shared.counts(), (1, 1));
    // The next change starts a saver, which saves both.
    settings
        .shared
        .seams
        .refuse_threads
        .store(false, Ordering::Relaxed);
    settings.set_bool("more", true).expect("room");
    assert_eq!(join_savers(&settings), 1);
    assert_eq!(settings.last_error(), None);
    assert_eq!(on_disk(&folder).shared.counts(), (2, 0));
}

#[test]
fn a_saver_that_panics_blocks_no_flush() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    settings
        .shared
        .file
        .on_step(|_| panic!("a test ends the saver"));
    settings.set_bool("on", true).expect("room");
    let saver = settings.shared.seams.savers.lock().expect("no panic").pop();
    let saver = saver.expect("a saver");
    assert!(within("the saver", move || saver.join().is_err()));
    write_again(&settings);
    assert_eq!(flush(&settings), Ok(()), "a new saver starts");
    assert_eq!(join_savers(&settings), 1);
    settings.set_bool("more", true).expect("room");
    assert_eq!(join_savers(&settings), 1);
    assert_eq!(on_disk(&folder).shared.counts(), (2, 0));
}

#[test]
fn a_worker_change_is_saved_too() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let worker = settings.clone();
    within("a change", move || worker.set_bool("on", true)).expect("room");
    assert_eq!(join_savers(&settings), 1);
    assert_eq!(on_disk(&folder).bool("on"), Some(true));
}

#[test]
fn a_dropped_handle_still_saves() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let held = hold_writes(&settings);
    settings.set_bool("on", true).expect("room");
    let saver = settings.shared.seams.savers.lock().expect("no panic").pop();
    drop(settings);
    held.reach();
    held.let_go();
    let saver = saver.expect("a saver");
    assert!(within("the saver", move || saver.join().is_ok()));
    assert_eq!(on_disk(&folder).bool("on"), Some(true));
}

#[test]
fn a_clone_sees_the_same_state() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let clone = settings.clone();
    clone.set_i64("n", 7).expect("room");
    assert_eq!(settings.i64("n"), Some(7));
    settings.clear();
    assert_eq!(clone.i64("n"), None);
    join_savers(&settings);
}

#[test]
fn a_damaged_file_stays_until_the_first_save() {
    let folder = TemporaryFolder::new();
    let path = folder.join("app.settings");
    let damaged = [
        (&b"FBS\x01\x05"[..], SettingsError::Corrupt),
        (&b""[..], SettingsError::Corrupt),
        (&b"damaged"[..], SettingsError::Corrupt),
        (&[0; 64][..], SettingsError::Corrupt),
        (&[1; 65_537][..], SettingsError::Corrupt),
        (&b"FBS\x02\x00\x00"[..], SettingsError::UnknownVersion),
    ];
    for (bytes, error) in damaged {
        fs::write(&path, bytes).expect("a file");
        let opened = Settings::open_in(&folder, "app");
        assert_eq!(opened.err(), Some(error));
        let settings = Settings::open_empty_in(&folder, "app").expect("a start");
        assert_eq!(settings.shared.counts(), (0, 1));
        assert_eq!(settings.bool("on"), None);
        assert_eq!(fs::read(&path).expect("the file"), bytes, "it is untouched");
        settings.set_bool("on", true).expect("room");
        join_savers(&settings);
        assert_eq!(fs::read(&path).expect("the file"), ON_FILE);
    }
}

#[test]
fn a_flush_alone_replaces_a_damaged_file() {
    let folder = TemporaryFolder::new();
    fs::write(folder.join("app.settings"), b"damaged").expect("a file");
    let settings = Settings::open_empty_in(&folder, "app").expect("a start");
    assert_eq!(flush(&settings), Ok(()));
    assert_eq!(on_disk(&folder).shared.counts(), (0, 0));
}

#[test]
fn settings_debug_prints_counts_only() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let _pauses = fail_writes(&settings);
    settings.set_text("my-key", "my-value").expect("room");
    join_savers(&settings);
    let shown = format!("{settings:?}");
    assert_eq!(shown, "Settings { entries: 1, unsaved_changes: 1 }");
}

#[test]
fn an_error_is_one_fixed_sentence() {
    let errors = [
        SettingsError::BadName,
        SettingsError::BadKey,
        SettingsError::NotFinite,
        SettingsError::TooLarge,
        SettingsError::Full,
        SettingsError::Corrupt,
        SettingsError::UnknownVersion,
        SettingsError::NoFolders,
        SettingsError::FolderRefused,
        SettingsError::Io,
    ];
    let mut sentences = errors.map(|error| error.to_string()).to_vec();
    assert!(sentences.iter().all(|s| s.ends_with('.') && s.len() > 20));
    // A wrong key and a missing folder are the app's to put right: the sentence says how.
    assert!(sentences[1].contains("1 to 64 of a-z, 0-9"));
    assert!(sentences[7].contains("Settings::open_in"));
    let longest = format!("longer than {} bytes", crate::MAX_SETTING_TEXT_BYTES);
    assert!(sentences[3].contains(&longest));
    sentences.sort_unstable();
    sentences.dedup();
    assert_eq!(sentences.len(), errors.len());
}

#[test]
fn flush_ends_when_its_own_change_is_saved() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let held = hold_writes(&settings);
    settings.set_i64("n", 1).expect("room");
    held.reach();
    let flushed = start_flush_and_wait(&settings);
    settings.set_i64("n", 2).expect("room");
    held.let_go();
    held.reach();
    // The second write is held: only the first can have ended the flush.
    assert_eq!(flushed.recv_timeout(HANG / 2), Ok(Ok(())));
    held.let_go();
    join_savers(&settings);
}

#[test]
fn a_failed_save_is_tried_twice_more() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let pauses = fail_writes(&settings);
    settings.set_bool("on", true).expect("room");
    assert_eq!(join_savers(&settings), 1);
    let pauses: Vec<Duration> = pauses.try_iter().collect();
    assert_eq!(pauses, [100, 500].map(Duration::from_millis));
    assert_eq!(settings.last_error(), Some(SettingsError::Io));
}

#[test]
fn a_try_again_saves_the_newest_change() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let _pauses = fail_writes(&settings);
    let again = settings.clone();
    // The disk is good again in the first wait, and a change comes in it.
    *settings.shared.seams.on_pause.lock().expect("no panic") = Some(Box::new(move |_| {
        write_again(&again);
        again.set_i64("n", 2).expect("room");
    }));
    settings.set_i64("n", 1).expect("room");
    assert_eq!(flush(&settings), Ok(()), "it answers after the good try");
    assert_eq!(join_savers(&settings), 1);
    assert_eq!(settings.last_error(), None);
    assert_eq!(on_disk(&folder).i64("n"), Some(2));
    *settings.shared.seams.on_pause.lock().expect("no panic") = None;
}

#[test]
fn a_change_in_the_last_try_is_tried_too() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let pauses = fail_writes(&settings);
    let tries = Arc::new(AtomicUsize::new(0));
    let (count, changing) = (Arc::clone(&tries), Arc::downgrade(&settings.shared));
    settings.shared.file.on_step(move |step| {
        if step == Step::Created && count.fetch_add(1, Ordering::SeqCst) == 2 {
            let shared = changing.upgrade().expect("the test holds the settings");
            let changed = shared.change(|entries| entries.set("n", Value::I64(2)));
            changed.expect("room");
        }
        Err(io::Error::other("a test refuses the write"))
    });
    settings.set_i64("n", 1).expect("room");
    assert_eq!(join_savers(&settings), 1);
    assert_eq!(tries.load(Ordering::SeqCst), 6, "three for each change");
    assert_eq!(pauses.try_iter().count(), 4);
}

#[test]
fn a_flush_answers_after_the_last_try() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let pauses = fail_writes(&settings);
    settings.set_bool("on", true).expect("room");
    join_savers(&settings);
    assert_eq!(pauses.try_iter().count(), 2);
    // No saver runs now: the flush starts one, with tries of its own.
    assert_eq!(flush(&settings), Err(SettingsError::Io));
    assert_eq!(pauses.try_iter().count(), 2);
    join_savers(&settings);
}

#[test]
fn a_flush_with_no_thread_answers_an_error() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let refuse = &settings.shared.seams.refuse_threads;
    refuse.store(true, Ordering::Relaxed);
    settings.set_bool("on", true).expect("room");
    assert_eq!(flush(&settings), Err(SettingsError::Io));
    refuse.store(false, Ordering::Relaxed);
    assert_eq!(flush(&settings), Ok(()));
    join_savers(&settings);
}

#[test]
fn an_open_during_a_save_loses_no_change() {
    let folder = TemporaryFolder::new();
    let first = opened(&folder);
    let held = hold_writes(&first);
    first.set_i64("x", 1).expect("room");
    held.reach();
    drop(first);
    let second = opened(&folder);
    assert_eq!(second.i64("x"), Some(1));
    second.set_i64("y", 2).expect("room");
    held.let_go();
    held.let_go();
    join_savers(&second);
    let read = on_disk(&folder);
    assert_eq!((read.i64("x"), read.i64("y")), (Some(1), Some(2)));
    assert_eq!(second.last_error(), None);
}

#[test]
fn a_file_is_read_again_after_its_last_handle() {
    let folder = TemporaryFolder::new();
    let first = opened(&folder);
    first.set_bool("on", false).expect("room");
    join_savers(&first);
    drop(first);
    fs::write(folder.join("app.settings"), ON_FILE).expect("a file");
    assert_eq!(opened(&folder).bool("on"), Some(true));
}

#[test]
fn open_empty_on_open_settings_clears_them() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    settings.set_bool("on", true).expect("room");
    let empty = Settings::open_empty_in(&folder, "app").expect("a start");
    assert_eq!(settings.bool("on"), None);
    empty.set_i64("n", 1).expect("room");
    assert_eq!(settings.i64("n"), Some(1));
    join_savers(&settings);
    assert_eq!(on_disk(&folder).shared.counts(), (1, 0));
}

#[test]
fn a_zero_of_the_other_sign_is_a_change() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    settings.set_f64("n", -0.0).expect("room");
    settings.set_f64("n", 0.0).expect("room");
    join_savers(&settings);
    let read = on_disk(&folder).f64("n").expect("it is there");
    assert!(read.is_sign_positive());
}

/// The check is a `debug_assert!`, so a release build has none.
#[test]
fn a_read_of_a_bad_key_panics_in_debug() {
    let folder = TemporaryFolder::new();
    let settings = opened(&folder);
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| settings.text("BAD")));
    if cfg!(debug_assertions) {
        let panic = read.expect_err("a read of a bad key");
        let message = panic.downcast_ref::<String>().expect("a message");
        assert_eq!(message, BAD_KEY_IN_A_READ);
    } else {
        assert_eq!(read.expect("no panic"), None);
    }
}
