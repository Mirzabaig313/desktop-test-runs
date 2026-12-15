//! The installed port, end to end: `install_page_lock` sets the process's lock and a secret
//! buffer reaches it. A binary of its own, since the lock is process-global and the unit tests
//! of `framebind-text` use a seam per thread instead of reading it.

use std::sync::Mutex;

use framebind_text::{EditBuffer, LockedMemory, PageLock, install_page_lock, locked_memory};

/// Writes each call down: `(locked, start, len)`.
struct Recorder {
    calls: Mutex<Vec<(bool, usize, usize)>>,
}

impl PageLock for Recorder {
    fn lock(&self, start: usize, len: usize) -> bool {
        self.calls
            .lock()
            .expect("only this test locks it")
            .push((true, start, len));
        true
    }

    fn unlock(&self, start: usize, len: usize) {
        self.calls
            .lock()
            .expect("only this test locks it")
            .push((false, start, len));
    }
}

static RECORDER: Recorder = Recorder {
    calls: Mutex::new(Vec::new()),
};

#[test]
fn an_installed_lock_holds_a_secret_buffer_until_it_drops() {
    assert_eq!(locked_memory(), LockedMemory::NotAvailable, "no lock yet");
    let mut early = EditBuffer::new_secret();
    early.insert("typed before the host installed a lock");

    assert!(install_page_lock(&RECORDER));
    assert!(!install_page_lock(&RECORDER), "once per process");
    assert_eq!(locked_memory(), LockedMemory::Locked);

    let mut plain = EditBuffer::new("plain text is never locked");
    plain.insert("more");
    assert!(RECORDER.calls.lock().expect("single test").is_empty());

    let mut secret = EditBuffer::new_secret();
    secret.insert("hunter2");
    let start = secret.text().as_ptr() as usize;
    {
        let calls = RECORDER.calls.lock().expect("single test");
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert!(calls[0].0 && calls[0].1 == start && calls[0].2 >= 7);
    }
    drop(secret);
    let calls = RECORDER.calls.lock().expect("single test");
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!((calls[1].0, calls[1].1), (false, start), "unlocked at drop");
    drop((early, plain));
}
