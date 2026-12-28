use std::cell::Cell;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryPoint {
    Body,
    Complete,
}

thread_local! {
    static ASKED: Cell<Option<EntryPoint>> = const { Cell::new(None) };
}

/// Makes the next call of `at` on this thread panic.
pub(crate) fn panic_at(at: EntryPoint) {
    ASKED.with(|asked| asked.set(Some(at)));
}

pub(super) fn panic_if_asked(at: EntryPoint) {
    if ASKED.with(|asked| asked.get()) == Some(at) {
        ASKED.with(|asked| asked.set(None));
        panic!("a delegate fault");
    }
}
