//! Counts of what a decode makes and releases, on this thread, for the tests.

use std::cell::{Cell, RefCell};

use super::Owned;

thread_local! {
    static MADE: Cell<i64> = const { Cell::new(0) };
    static RELEASED: Cell<i64> = const { Cell::new(0) };
    static THUMBNAILS: Cell<u32> = const { Cell::new(0) };
    static BUFFERS: Cell<u32> = const { Cell::new(0) };
    static DATA_RETAINS: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn reset() {
    MADE.set(0);
    RELEASED.set(0);
    THUMBNAILS.set(0);
    BUFFERS.set(0);
    DATA_RETAINS.with_borrow_mut(Vec::clear);
}

pub(super) fn count_made() {
    MADE.set(MADE.get() + 1);
}

pub(super) fn count_released() {
    RELEASED.set(RELEASED.get() + 1);
}

pub(super) fn count_thumbnail() {
    THUMBNAILS.set(THUMBNAILS.get() + 1);
}

pub(super) fn count_buffer() {
    BUFFERS.set(BUFFERS.get() + 1);
}

pub(super) fn note_data_retains(data: &Owned) {
    // SAFETY: a live `CFData` held by `data`.
    let count = unsafe { super::bindings::CFGetRetainCount(data.as_ptr()) };
    DATA_RETAINS.with_borrow_mut(|retains| retains.push(count));
}

pub(crate) fn made() -> i64 {
    MADE.get()
}

pub(crate) fn released() -> i64 {
    RELEASED.get()
}

pub(crate) fn thumbnails() -> u32 {
    THUMBNAILS.get()
}

pub(crate) fn buffers() -> u32 {
    BUFFERS.get()
}

pub(crate) fn data_retains() -> Vec<isize> {
    DATA_RETAINS.with_borrow(Vec::clone)
}
