use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, TryLockError};

use framebind_text::PageLock;

use super::*;

const KIB: u64 = 1024;
const BASE: usize = 0x10_0000;

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Lock(usize, usize),
    Unlock(usize, usize),
}

/// Records its calls and can refuse `mlock`. With `watched_locks` it also records whether the
/// book's lock was held during each call.
#[derive(Default)]
struct FakeKernel {
    calls: Mutex<Vec<Call>>,
    refuse: AtomicBool,
    book: OnceLock<&'static Mutex<PageBook>>,
    book_held: Mutex<Vec<bool>>,
}

impl FakeKernel {
    fn calls(&self) -> Vec<Call> {
        std::mem::take(&mut *self.calls.lock().expect("the tests do not panic here"))
    }

    fn book_held(&self) -> Vec<bool> {
        std::mem::take(&mut *self.book_held.lock().expect("the tests do not panic here"))
    }

    /// `try_lock` on a mutex that this thread holds gives `WouldBlock`.
    fn note_book_state(&self) {
        let Some(book) = self.book.get() else {
            return;
        };
        let held = matches!(book.try_lock(), Err(TryLockError::WouldBlock));
        self.book_held
            .lock()
            .expect("the tests do not panic here")
            .push(held);
    }
}

impl Kernel for FakeKernel {
    fn mlock(&self, start: usize, len: usize) -> bool {
        self.note_book_state();
        self.calls
            .lock()
            .expect("the tests do not panic here")
            .push(Call::Lock(start, len));
        !self.refuse.load(Ordering::Relaxed)
    }

    fn munlock(&self, start: usize, len: usize) {
        self.note_book_state();
        self.calls
            .lock()
            .expect("the tests do not panic here")
            .push(Call::Unlock(start, len));
    }
}

fn locks(page: usize, limit: u64) -> PageLocks<FakeKernel> {
    PageLocks::new(FakeKernel::default(), page, limit)
}

/// Leaked, since the kernel holds a reference to the book.
fn watched_locks(page: usize, limit: u64) -> &'static PageLocks<FakeKernel> {
    let locks: &'static PageLocks<FakeKernel> = Box::leak(Box::new(locks(page, limit)));
    assert!(
        locks.kernel.book.set(&locks.book).is_ok(),
        "set once, just made"
    );
    locks
}

/// Tags in the top byte of a pointer, as scudo with MTE and Android's tagged pointers use them.
const TAG_A: usize = 0x0b << 56;
const TAG_B: usize = 0xb4 << 56;

#[test]
fn overlapping_ranges_lock_a_page_once() {
    let mut book = PageBook::new(4096, 64 * KIB);
    assert!(book.add(BASE + 100, 100));
    assert!(book.add(BASE + 2000, 100), "the same page, another range");
    assert_eq!(book.pages_held(), 1);
    assert!(
        book.remove(BASE + 100, 100).is_empty(),
        "the page is still held"
    );
    assert_eq!(book.pages_held(), 1);
    let freed = book.remove(BASE + 2000, 100);
    assert_eq!(freed.len(), 1);
    assert_eq!((freed[0].start, freed[0].end), (BASE, BASE + 4096));
    assert_eq!(book.pages_held(), 0);
}

#[test]
fn unlock_to_zero_unlocks_the_page() {
    let locks = locks(4096, 64 * KIB);
    assert!(locks.lock(BASE + 4000, 200), "a range over two pages");
    assert_eq!(locks.kernel.calls(), [Call::Lock(BASE, 8192)]);
    locks.unlock(BASE + 4000, 200);
    assert_eq!(
        locks.kernel.calls(),
        [Call::Unlock(BASE, 8192)],
        "one call for the run of pages"
    );
}

#[test]
fn a_shared_page_stays_until_the_last_unlock() {
    let locks = locks(4096, 64 * KIB);
    assert!(locks.lock(BASE + 10, 10));
    assert!(locks.lock(BASE + 4090, 100));
    locks.kernel.calls();
    locks.unlock(BASE + 4090, 100);
    assert_eq!(locks.kernel.calls(), [Call::Unlock(BASE + 4096, 4096)]);
    locks.unlock(BASE + 10, 10);
    assert_eq!(locks.kernel.calls(), [Call::Unlock(BASE, 4096)]);
}

#[test]
fn a_request_past_the_bound_is_refused_whole() {
    let locks = locks(4096, 64 * KIB);
    for page in 0..15 {
        assert!(locks.lock(BASE + page * 4096, 8), "page {page}");
    }
    locks.kernel.calls();
    assert!(
        !locks.lock(BASE + 15 * 4096 + 4000, 200),
        "two pages, room for one"
    );
    assert!(locks.kernel.calls().is_empty(), "the kernel was not asked");
    assert!(
        locks.lock(BASE + 15 * 4096, 8),
        "nothing of the refused call is held"
    );
    assert!(!locks.lock(BASE + 16 * 4096, 8), "the bound is 16 pages");
}

#[test]
fn the_bound_is_the_smaller_of_the_limit_and_the_maximum() {
    let cases: [(usize, u64, usize); 7] = [
        (4096, 64 * KIB, 16),
        (16384, 64 * KIB, 4),
        (4096, 1 << 30, MAX_LOCKED_PAGES),
        (16384, 1 << 30, MAX_LOCKED_PAGES),
        (4096, u64::MAX, MAX_LOCKED_PAGES),
        (4096, 0, 0),
        (4096, 5000, 1),
    ];
    for (page, limit, pages) in cases {
        let mut book = PageBook::new(page, limit);
        let taken = (0..2 * MAX_LOCKED_PAGES)
            .take_while(|i| book.add(BASE + i * page, 1))
            .count();
        assert_eq!(taken, pages, "page {page}, limit {limit}");
    }
}

#[test]
fn a_failed_mlock_releases_only_this_calls_pages() {
    let locks = locks(4096, 64 * KIB);
    assert!(locks.lock(BASE, 100), "page 0, held by another buffer");
    locks.kernel.calls();
    locks.kernel.refuse.store(true, Ordering::Relaxed);
    assert!(
        !locks.lock(BASE + 4000, 200),
        "pages 0 and 1, refused by the kernel"
    );
    assert_eq!(
        locks.kernel.calls(),
        [Call::Lock(BASE, 8192), Call::Unlock(BASE + 4096, 4096)],
        "only the new page goes back; page 0 stays locked"
    );
    locks.unlock(BASE, 100);
    assert_eq!(locks.kernel.calls(), [Call::Unlock(BASE, 4096)]);
}

#[test]
fn unlocking_a_range_never_locked_changes_nothing() {
    let locks = locks(4096, 64 * KIB);
    locks.unlock(BASE, 100);
    assert!(locks.kernel.calls().is_empty());
    assert!(locks.lock(BASE + 4096, 100));
    locks.kernel.calls();
    locks.unlock(BASE, 100);
    assert!(locks.kernel.calls().is_empty(), "another page stays held");
}

#[test]
fn an_empty_or_wrapping_range_is_refused() {
    let locks = locks(4096, 64 * KIB);
    assert!(!locks.lock(BASE, 0));
    assert!(!locks.lock(usize::MAX - 10, 100));
    assert!(locks.kernel.calls().is_empty());
}

#[test]
fn the_limit_line_is_words_and_a_number() {
    assert_eq!(limit_line(65_536), "memlock_kib=64");
    assert_eq!(limit_line(0), "memlock_kib=0");
    assert_eq!(limit_line(u64::MAX), "memlock_kib=unlimited");
}

#[test]
fn the_kernel_runs_with_the_books_lock_held() {
    let locks = watched_locks(4096, 64 * KIB);
    assert!(locks.lock(BASE + 10, 10));
    locks.unlock(BASE + 10, 10);
    locks.kernel.refuse.store(true, Ordering::Relaxed);
    assert!(!locks.lock(BASE + 8192, 10), "refused, then given back");
    assert_eq!(locks.kernel.calls().len(), 4, "lock, unlock, lock, unlock");
    assert_eq!(
        locks.kernel.book_held(),
        [true; 4],
        "a call that runs after the guard drops can unlock a page another thread just locked"
    );
}

#[test]
fn pointers_that_differ_in_their_tag_share_a_page() {
    let locks = locks(4096, 64 * KIB);
    assert!(locks.lock(TAG_A | (BASE + 10), 10));
    assert!(locks.lock(TAG_B | (BASE + 100), 10));
    locks.kernel.calls();
    locks.unlock(TAG_A | (BASE + 10), 10);
    assert!(
        locks.kernel.calls().is_empty(),
        "the other buffer still holds the page"
    );
    locks.unlock(TAG_B | (BASE + 100), 10);
    assert_eq!(locks.kernel.calls(), [Call::Unlock(BASE, 4096)]);
}

#[test]
fn a_page_seen_under_two_tags_counts_once_against_the_bound() {
    let mut book = PageBook::new(4096, 4096);
    assert!(book.add(TAG_A | (BASE + 10), 10));
    assert!(
        book.add(TAG_B | (BASE + 100), 10),
        "the same page, so no new page"
    );
    assert_eq!(book.pages_held(), 1);
}

#[test]
fn the_tag_byte_is_stripped_from_an_address() {
    assert_eq!(strip_tag(TAG_A | BASE), BASE);
    assert_eq!(strip_tag(TAG_B | BASE), BASE);
    assert_eq!(strip_tag(BASE), BASE, "an untagged address is unchanged");
    let pages = PageBook::new(4096, 64 * KIB).pages_of(TAG_B | (BASE + 4000), 200);
    assert_eq!(pages, Some(BASE / 4096..BASE / 4096 + 2));
}

#[test]
fn the_windows_limit_is_the_raise_of_the_working_set() {
    assert_eq!(lockable_bytes(true, 4096), 64 * 4 * KIB);
    assert_eq!(limit_line(lockable_bytes(true, 4096)), "memlock_kib=256");
    assert_eq!(
        lockable_bytes(false, 4096),
        0,
        "a refused raise locks nothing"
    );
    assert_eq!(
        lockable_bytes(true, usize::MAX),
        (64u64).saturating_mul(usize::MAX as u64)
    );
}

/// The variable that makes this test binary, run again as a child, install the lock.
#[cfg(target_os = "linux")]
const CHILD: &str = "FRAMEBIND_HOST_PAGE_LOCK_CHILD";

/// A second caller finds the lock installed, also while the first has made it and not yet installed
/// it. In a process of its own, since the lock is the process's.
#[cfg(target_os = "linux")]
#[test]
fn no_install_returns_before_the_lock_is_there() {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use framebind_text::{LockedMemory, locked_memory};

    if std::env::var_os(CHILD).is_none() {
        let test = "page_lock::tests::no_install_returns_before_the_lock_is_there";
        let output = std::process::Command::new(std::env::current_exe().expect("this program"))
            .args(["--exact", test, "--test-threads=1"])
            .env(CHILD, "1")
            .output()
            .expect("the test binary runs again");
        let shown = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{shown}");
        assert!(shown.contains("1 passed"), "the test ran: {shown}");
        return;
    }
    // glibc's values, as `framebind-linux` gives them.
    const GLIBC: Constants = Constants {
        rlimit_memlock: 8,
        sc_pagesize: 30,
        rlim_infinity: u64::MAX,
    };
    // A hang guard only.
    const LONG: Duration = Duration::from_secs(10);
    let (made, is_made) = channel();
    let (go, may_go) = channel::<()>();
    *posix::BEFORE_INSTALL.lock().expect("no test panicked") = Some(Box::new(move || {
        made.send(()).expect("the test waits");
        let _ = may_go.recv_timeout(LONG);
    }));
    let first = std::thread::spawn(|| install(&GLIBC, &|_| {}));
    is_made
        .recv_timeout(LONG)
        .expect("the first makes the lock");
    assert_eq!(locked_memory(), LockedMemory::NotAvailable, "not yet");
    install(&GLIBC, &|line| panic!("a second line: {line}"));
    let after_the_second = locked_memory();
    go.send(()).expect("the first waits");
    first.join().expect("the first installs");
    assert_ne!(after_the_second, LockedMemory::NotAvailable);
}

#[cfg(target_os = "windows")]
#[test]
fn virtual_lock_logs_its_limit() {
    let lines = Mutex::new(Vec::new());
    let first = install(&|line: &str| lines.lock().expect("lock").push(line.to_owned()));
    let again = install(&|line: &str| lines.lock().expect("lock").push(line.to_owned()));
    let lines = lines.into_inner().expect("lock");
    println!("lines={lines:?} installed={first:?}");
    assert_eq!(first, again, "the second call finds what the first did");
    assert_eq!(lines.len(), 1, "one line, once");
    assert!(lines[0].starts_with("memlock_kib="), "{lines:?}");
    let page = first.page_size;
    assert_eq!(
        first.limit_bytes,
        lockable_bytes(true, page),
        "the raise was refused"
    );
    let locks = PageLocks::new(WindowsKernel, page, first.limit_bytes);
    let buffer = vec![0u8; page * (MAX_LOCKED_PAGES + 1)];
    let base = buffer.as_ptr().expose_provenance().next_multiple_of(page);
    let locked = (0..MAX_LOCKED_PAGES)
        .filter(|&n| locks.lock(base + n * page, page))
        .count();
    println!("locked_pages={locked}");
    assert_eq!(locked, MAX_LOCKED_PAGES, "every page locks");
    for n in 0..MAX_LOCKED_PAGES {
        locks.unlock(base + n * page, page);
    }
}
