//! `spawn`'s bounded pool, driven directly: threads on demand up to the limit, the bounded
//! queue, push order kept while a thread retires (statistically, and forced in both orders),
//! panics, idle threads ending, and the close.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex, PoisonError, mpsc};
use std::thread::{self, ThreadId};
use std::time::Duration;

use super::drops::Counter;
use super::{WAIT, app_with};
use crate::test_support::Bomb;
use crate::ui_channel::pool::{Job, SPAWN_KEEP_ALIVE, SpawnPool, WorkerStep};
use crate::ui_channel::{SPAWN_QUEUE_CAPACITY, SPAWN_THREADS, ui_inbox};

/// A job that reports the thread it runs on.
fn reporting(started: &mpsc::Sender<ThreadId>) -> Job {
    let started = started.clone();
    Box::new(move || {
        started.send(thread::current().id()).ok();
    })
}

/// A job that reports its thread, then runs until `release` is sent (or a hang guard ends).
fn blocking(started: &mpsc::Sender<ThreadId>) -> (Job, mpsc::Sender<()>) {
    let started = started.clone();
    let (release, released) = mpsc::channel::<()>();
    let job: Job = Box::new(move || {
        started.send(thread::current().id()).ok();
        released.recv_timeout(WAIT).ok();
    });
    (job, release)
}

fn queue(pool: &SpawnPool, job: Job) {
    assert!(pool.push(job).is_ok(), "queued");
}

fn started_on(started: &mpsc::Receiver<ThreadId>) -> ThreadId {
    started.recv_timeout(WAIT).expect("the job starts")
}

/// Closes `pool` and joins every thread it started.
fn close_and_join(pool: &SpawnPool) {
    pool.close();
    for handle in pool.take_handles() {
        handle.join().expect("a pool thread ends");
    }
    assert_eq!(pool.live(), 0);
}

/// Makes the pool's workers report `step` the first time they reach it, and (except at
/// `Idle`) wait there for the returned sender's signal.
fn park_once_at(
    pool: &SpawnPool,
    step: WorkerStep,
) -> (mpsc::Receiver<ThreadId>, mpsc::Sender<()>) {
    let (parked_tx, parked) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let armed = AtomicBool::new(true);
    pool.park_workers(Box::new(move |at| {
        if at == step && armed.swap(false, Ordering::SeqCst) {
            parked_tx.send(thread::current().id()).ok();
            // At `Idle` the worker holds the pool's lock: it is only reported, not held.
            if step != WorkerStep::Idle {
                let released = released.lock().unwrap_or_else(PoisonError::into_inner);
                released.recv_timeout(WAIT).expect("released");
            }
        }
    }));
    (parked, release)
}

#[test]
fn no_thread_before_the_first_job() {
    let pool = SpawnPool::with_limits(SPAWN_THREADS, SPAWN_KEEP_ALIVE);
    assert_eq!(pool.live(), 0);
    assert!(pool.take_handles().is_empty());
}

#[test]
fn threads_are_made_on_demand_up_to_the_limit() {
    let pool = SpawnPool::with_limits(SPAWN_THREADS, SPAWN_KEEP_ALIVE);
    let (tx, started) = mpsc::channel();
    let (a, release_a) = blocking(&tx);
    let (b, release_b) = blocking(&tx);
    queue(&pool, a);
    queue(&pool, b);
    assert_ne!(started_on(&started), started_on(&started), "two threads");
    assert_eq!(pool.live(), 2);
    queue(&pool, reporting(&tx));
    assert_eq!((pool.waiting(), pool.live()), (1, 2), "the third waits");
    release_a.send(()).unwrap();
    started_on(&started);
    release_b.send(()).unwrap();
    close_and_join(&pool);
}

#[test]
fn two_pushes_with_one_idle_thread_both_start() {
    let pool = SpawnPool::with_limits(SPAWN_THREADS, SPAWN_KEEP_ALIVE);
    let (idle, _never) = park_once_at(&pool, WorkerStep::Idle);
    let (tx, started) = mpsc::channel();
    queue(&pool, reporting(&tx));
    started_on(&started);
    // Reported with the lock held, just before the wait: the next push sees it idle.
    idle.recv_timeout(WAIT).expect("the thread goes idle");
    assert_eq!(pool.live(), 1);
    let (a, release_a) = blocking(&tx);
    let (b, release_b) = blocking(&tx);
    queue(&pool, a);
    queue(&pool, b);
    assert_ne!(
        started_on(&started),
        started_on(&started),
        "both start, on two threads"
    );
    assert_eq!(pool.live(), 2);
    release_a.send(()).unwrap();
    release_b.send(()).unwrap();
    close_and_join(&pool);
}

#[test]
fn a_full_queue_hands_the_job_back() {
    let pool = SpawnPool::with_limits(SPAWN_THREADS, SPAWN_KEEP_ALIVE);
    let (tx, started) = mpsc::channel();
    let (a, release_a) = blocking(&tx);
    let (b, release_b) = blocking(&tx);
    queue(&pool, a);
    queue(&pool, b);
    started_on(&started);
    started_on(&started);
    for _ in 0..SPAWN_QUEUE_CAPACITY {
        queue(&pool, Box::new(|| {}));
    }
    let ran = Arc::new(AtomicBool::new(false));
    let r = Arc::clone(&ran);
    let refused = pool.push(Box::new(move || r.store(true, Ordering::SeqCst)));
    let job = refused.expect_err("a full queue hands the job back");
    assert_eq!(pool.waiting(), SPAWN_QUEUE_CAPACITY);
    drop(job);
    release_a.send(()).unwrap();
    release_b.send(()).unwrap();
    close_and_join(&pool);
    assert!(!ran.load(Ordering::SeqCst), "the refused job never ran");
}

#[test]
fn a_panicking_job_leaves_its_thread_for_the_next() {
    let pool = SpawnPool::with_limits(1, SPAWN_KEEP_ALIVE);
    let (tx, started) = mpsc::channel();
    let first = tx.clone();
    queue(
        &pool,
        Box::new(move || {
            first.send(thread::current().id()).ok();
            panic!("the job panics");
        }),
    );
    queue(&pool, reporting(&tx));
    let (panicked_on, next_on) = (started_on(&started), started_on(&started));
    assert_eq!(panicked_on, next_on, "the same thread ran the next job");
    assert_eq!(pool.live(), 1);
    close_and_join(&pool);
}

#[test]
fn jobs_start_in_push_order_while_a_thread_retires() {
    let pool = SpawnPool::with_limits(1, Duration::ZERO);
    let log: Arc<Mutex<Vec<(u32, char)>>> = Arc::default();
    let (done_tx, done) = mpsc::channel();
    for round in 0..1_000 {
        for letter in ['A', 'B'] {
            let (log, done_tx) = (Arc::clone(&log), done_tx.clone());
            let job: Job = Box::new(move || {
                log.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((round, letter));
                done_tx.send(()).ok();
            });
            queue(&pool, job);
        }
        for _ in 0..2 {
            done.recv_timeout(WAIT).expect("no job is stranded");
        }
    }
    let log = log.lock().unwrap_or_else(PoisonError::into_inner);
    let expected: Vec<(u32, char)> = (0..1_000)
        .flat_map(|round| [(round, 'A'), (round, 'B')])
        .collect();
    assert!(*log == expected, "every round once, A before B");
    drop(log);
    close_and_join(&pool);
}

#[test]
fn an_idle_thread_ends() {
    let pool = SpawnPool::with_limits(SPAWN_THREADS, Duration::ZERO);
    let (tx, started) = mpsc::channel();
    queue(&pool, reporting(&tx));
    started_on(&started);
    for handle in pool.take_handles() {
        handle.join().expect("the idle thread ends by itself");
    }
    assert_eq!(pool.live(), 0);
}

#[test]
fn close_drops_waiting_jobs_on_the_closing_thread_and_ends_the_threads() {
    let pool = SpawnPool::with_limits(SPAWN_THREADS, SPAWN_KEEP_ALIVE);
    let (tx, started) = mpsc::channel();
    let (a, release_a) = blocking(&tx);
    let (b, release_b) = blocking(&tx);
    queue(&pool, a);
    queue(&pool, b);
    started_on(&started);
    started_on(&started);
    let counter = Counter::default();
    let held = counter.make();
    queue(&pool, Box::new(move || drop(held)));
    pool.close();
    assert_eq!(counter.drops(), 1, "the waiting job was dropped unrun");
    assert_eq!(
        counter.drops_on(thread::current().id()),
        1,
        "on the closing thread"
    );
    assert!(
        pool.push(Box::new(|| {})).is_err(),
        "a closed pool hands jobs back"
    );
    release_a.send(()).unwrap();
    release_b.send(()).unwrap();
    for handle in pool.take_handles() {
        handle
            .join()
            .expect("the running jobs finish and their threads end");
    }
    assert_eq!(pool.live(), 0);
}

#[test]
fn a_push_before_a_timed_out_thread_retires_is_taken_by_that_thread() {
    let pool = SpawnPool::with_limits(1, Duration::ZERO);
    let (parked, release) = park_once_at(&pool, WorkerStep::TimedOut);
    let (tx, started) = mpsc::channel();
    queue(&pool, reporting(&tx));
    let first = started_on(&started);
    // Its wait timed out; it has not looked at the queue again yet and still counts as idle.
    assert_eq!(parked.recv_timeout(WAIT).expect("parked"), first);
    queue(&pool, reporting(&tx));
    assert_eq!(
        pool.live(),
        1,
        "no new thread: the push claimed the idle one"
    );
    release.send(()).unwrap();
    assert_eq!(started_on(&started), first, "the same thread takes the job");
    close_and_join(&pool);
}

#[test]
fn a_push_after_a_thread_retired_starts_a_new_one() {
    let pool = SpawnPool::with_limits(1, Duration::ZERO);
    let (parked, release) = park_once_at(&pool, WorkerStep::Retired);
    let (tx, started) = mpsc::channel();
    queue(&pool, reporting(&tx));
    let first = started_on(&started);
    // It retired under the lock: it no longer counts as live, though it has not exited.
    assert_eq!(parked.recv_timeout(WAIT).expect("parked"), first);
    assert_eq!(pool.live(), 0);
    queue(&pool, reporting(&tx));
    assert_ne!(
        started_on(&started),
        first,
        "a new thread runs it: not stranded"
    );
    release.send(()).unwrap();
    close_and_join(&pool);
}

#[test]
fn the_apps_drop_closes_its_pool() {
    let (app, inbox) = app_with(ui_inbox);
    assert!(inbox.pool().push(Box::new(|| {})).is_ok());
    drop(app);
    assert!(
        inbox.pool().push(Box::new(|| {})).is_err(),
        "closed with the app"
    );
    close_and_join(inbox.pool());
}

#[test]
fn a_payload_whose_drop_panics_leaves_the_thread_for_the_next_job() {
    let pool = SpawnPool::with_limits(SPAWN_THREADS, SPAWN_KEEP_ALIVE);
    let (tx, started) = mpsc::channel();
    // Both wait for each other, so they run at once on two threads whatever the schedule.
    let together = Arc::new(Barrier::new(2));
    for make in [Bomb::new, Bomb::nested] {
        let (reported, together) = (tx.clone(), Arc::clone(&together));
        queue(
            &pool,
            Box::new(move || {
                reported.send(thread::current().id()).ok();
                together.wait();
                std::panic::panic_any(make());
            }),
        );
    }
    started_on(&started);
    started_on(&started);
    for _ in 0..2 {
        queue(&pool, reporting(&tx));
    }
    started_on(&started);
    started_on(&started);
    // Which thread ran which job is the schedule's choice; that no thread died is not.
    let threads = pool.take_handles();
    assert_eq!(threads.len(), 2);
    assert!(
        threads.iter().all(|t| !t.is_finished()),
        "no pool thread died"
    );
    assert_eq!(pool.live(), 2, "both threads still live, and counted");
    pool.close();
    for thread in threads {
        assert!(
            thread.join().is_ok(),
            "each ended by retiring, not by a panic"
        );
    }
}

#[test]
fn close_wakes_an_idle_thread() {
    let pool = SpawnPool::with_limits(1, SPAWN_KEEP_ALIVE);
    let (step_tx, steps) = mpsc::channel();
    let step_tx = Mutex::new(step_tx);
    pool.park_workers(move |step| {
        let step_tx = step_tx.lock().unwrap_or_else(PoisonError::into_inner);
        step_tx.send(step).ok();
    });
    let (tx, started) = mpsc::channel();
    queue(&pool, reporting(&tx));
    started_on(&started);
    assert_eq!(steps.recv_timeout(WAIT), Ok(WorkerStep::Idle));
    pool.close();
    // Well before the keep-alive: only the close's wake can end the wait this soon. Other
    // steps (a spurious wake reports `Woken` and `Idle` again) are skipped.
    loop {
        let step = steps
            .recv_timeout(WAIT)
            .expect("the close ends the wait well before 30 s");
        if step == WorkerStep::Retired {
            break;
        }
    }
    close_and_join(&pool);
}

#[test]
fn a_pool_made_after_the_close_hands_its_jobs_back() {
    let (app, inbox) = app_with(ui_inbox);
    drop(app);
    assert!(
        inbox.pool().push(Box::new(|| {})).is_err(),
        "closed at once"
    );
    assert!(inbox.pool().take_handles().is_empty(), "no thread started");
}

#[test]
fn a_thread_that_unwinds_is_uncounted_and_a_push_starts_another() {
    let pool = SpawnPool::with_limits(1, SPAWN_KEEP_ALIVE);
    let armed = AtomicBool::new(true);
    // An unwind no job can cause: the test's own hook panics while the thread counts as idle.
    pool.park_workers(move |step| {
        if step == WorkerStep::Idle && armed.swap(false, Ordering::SeqCst) {
            panic!("the worker unwinds while idle");
        }
    });
    let (tx, started) = mpsc::channel();
    queue(&pool, reporting(&tx));
    let first = started_on(&started);
    let unwound = pool.take_handles().pop().expect("one thread").join();
    assert!(unwound.is_err(), "the thread unwound");
    assert_eq!(pool.live(), 0, "uncounted as live and as idle");
    queue(&pool, reporting(&tx));
    assert_ne!(
        started_on(&started),
        first,
        "a new thread runs the next job"
    );
    close_and_join(&pool);
}

#[test]
fn a_thread_that_unwinds_after_a_claim_hands_the_job_to_another_idle_thread() {
    let pool = SpawnPool::with_limits(SPAWN_THREADS, SPAWN_KEEP_ALIVE);
    let (step_tx, steps) = mpsc::channel();
    let step_tx = Mutex::new(step_tx);
    let armed = AtomicBool::new(true);
    // An unwind no job can cause: the first thread woken by a claim panics in the test's hook,
    // after the wake and before it takes the claim.
    pool.park_workers(move |step| {
        step_tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(step)
            .ok();
        if step == WorkerStep::Woken && armed.swap(false, Ordering::SeqCst) {
            panic!("the woken worker unwinds");
        }
    });
    let (tx, started) = mpsc::channel();
    let together = Arc::new(Barrier::new(2));
    for _ in 0..2 {
        let (reported, together) = (tx.clone(), Arc::clone(&together));
        queue(
            &pool,
            Box::new(move || {
                reported.send(thread::current().id()).ok();
                together.wait();
            }),
        );
    }
    started_on(&started);
    started_on(&started);
    let mut idle = 0;
    while idle < 2 {
        if steps.recv_timeout(WAIT).expect("both go idle") == WorkerStep::Idle {
            idle += 1;
        }
    }
    // Claims one of the two idle threads, which unwinds: its guard hands the job to the other.
    queue(&pool, reporting(&tx));
    started_on(&started);
    // The unwound thread may not have reached its guard yet: the counts are read after the
    // joins below.
    pool.close();
    let ended: Vec<bool> = pool
        .take_handles()
        .into_iter()
        .map(|t| t.join().is_ok())
        .collect();
    assert_eq!(
        ended.iter().filter(|ok| !**ok).count(),
        1,
        "one thread unwound"
    );
    assert_eq!(pool.live(), 0, "the unwound thread is uncounted once");
}

#[test]
fn a_thread_that_unwinds_after_it_retired_is_uncounted_once() {
    let pool = SpawnPool::with_limits(1, SPAWN_KEEP_ALIVE);
    // An unwind no job can cause: the thread panics in the test's hook after it retired, when
    // it has already taken itself out of the counts.
    pool.park_workers(|step| {
        if step == WorkerStep::Retired {
            panic!("the retired worker unwinds");
        }
    });
    let (tx, started) = mpsc::channel();
    queue(&pool, reporting(&tx));
    started_on(&started);
    pool.close();
    let ended: Vec<bool> = pool
        .take_handles()
        .into_iter()
        .map(|t| t.join().is_ok())
        .collect();
    assert_eq!(ended, [false], "the thread unwound");
    assert_eq!(pool.live(), 0, "uncounted once, not twice");
}

#[test]
fn close_drops_every_waiting_job_when_their_drops_panic_and_re_raises_the_first() {
    let pool = SpawnPool::with_limits(1, SPAWN_KEEP_ALIVE);
    let (tx, started) = mpsc::channel();
    let (blocker, release) = blocking(&tx);
    queue(&pool, blocker);
    started_on(&started);
    let counter = Counter::default();
    for message in [
        "the first job's drop panics",
        "the second job's drop panics",
    ] {
        // A tuple drops its fields in order: the count, then the bomb.
        let held = (counter.make(), Bomb::saying(message));
        queue(&pool, Box::new(move || drop(held)));
    }
    // Dropped as one queue, the second job's drop would panic while the first's unwinds: an
    // abort.
    let closed = catch_unwind(AssertUnwindSafe(|| pool.close()));
    let payload = closed.expect_err("the first job's panic is re-raised");
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"the first job's drop panics")
    );
    assert_eq!(counter.drops(), 2, "both waiting jobs dropped");
    release.send(()).unwrap();
    for handle in pool.take_handles() {
        handle
            .join()
            .expect("the running job finishes and its thread ends");
    }
    assert_eq!(pool.live(), 0);
}

/// O-8: the OS refuses to start a thread while none lives. The job is handed back, and
/// nothing is left counted or queued.
#[test]
fn a_thread_the_os_refuses_hands_the_job_back_when_none_lives() {
    let pool = SpawnPool::with_limits(SPAWN_THREADS, SPAWN_KEEP_ALIVE);
    pool.refuse_thread_starts();
    let ran = Arc::new(AtomicBool::new(false));
    let r = Arc::clone(&ran);
    let refused = pool.push(Box::new(move || r.store(true, Ordering::SeqCst)));
    let job = refused.expect_err("no thread lives: the job is handed back");
    assert_eq!(pool.live(), 0, "the refused thread is not counted");
    assert_eq!(pool.waiting(), 0, "the job is not left queued");
    assert!(pool.take_handles().is_empty(), "no thread started");
    job();
    assert!(
        ran.load(Ordering::SeqCst),
        "the handed-back job is the one pushed"
    );
    close_and_join(&pool);
}

/// O-8: the OS refuses a second thread while one lives. The job waits for the live thread.
#[test]
fn a_thread_the_os_refuses_leaves_the_job_to_the_live_thread() {
    let pool = SpawnPool::with_limits(SPAWN_THREADS, SPAWN_KEEP_ALIVE);
    let (tx, started) = mpsc::channel();
    let (blocker, release) = blocking(&tx);
    queue(&pool, blocker);
    let first = started_on(&started);
    pool.refuse_thread_starts();
    queue(&pool, reporting(&tx));
    assert_eq!(pool.live(), 1, "only the first thread is counted");
    assert_eq!(pool.waiting(), 1, "the job waits");
    release.send(()).unwrap();
    assert_eq!(started_on(&started), first, "the live thread runs it");
    close_and_join(&pool);
}
