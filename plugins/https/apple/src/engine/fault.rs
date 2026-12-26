use std::cell::Cell;

/// The entry point that panics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryPoint {
    Body,
    Complete,
}

thread_local! {
    static ASKED: Cell<Option<EntryPoint>> = const { Cell::new(None) };
}

/// The next call of `at` on this thread panics.
pub(crate) fn panic_at(at: EntryPoint) {
    ASKED.with(|asked| asked.set(Some(at)));
}

pub(super) fn panic_if_asked(at: EntryPoint) {
    if ASKED.with(|asked| asked.get()) == Some(at) {
        ASKED.with(|asked| asked.set(None));
        panic!("a delegate fault");
    }
}
