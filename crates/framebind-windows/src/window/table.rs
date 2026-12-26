//! The windows of one thread and their states: what a window procedure finds its state by.
//!
//! The window's own number for a program (`GWLP_USERDATA`) is not used for it: any process of the
//! session can write that number with `SetWindowLongPtrW`, and a procedure that followed it as an
//! address would read where that process says. Here the window's handle is only a key, and what a
//! key finds is a state this thread put there.
//!
//! The table is borrowed only to find, add or take out an entry, never while a state's code runs: a
//! window procedure runs again inside the calls it makes, and finds the table free then. A state
//! taken out is handed back, so its last drop runs after the table is let go of.

use std::cell::RefCell;
use std::rc::Rc;

/// The states of the windows of one thread, by their handles' numbers. One entry for each open
/// window: it is added when the window has its state and taken out at the window's last message.
pub(crate) struct WindowTable<T> {
    entries: RefCell<Vec<(isize, Rc<T>)>>,
}

impl<T> WindowTable<T> {
    /// An empty table.
    pub(crate) const fn new() -> WindowTable<T> {
        WindowTable {
            entries: RefCell::new(Vec::new()),
        }
    }

    /// Gives the window `key` its `state`; the state it had before, which no window has after
    /// its last message, comes back to be dropped by the caller.
    pub(crate) fn insert(&self, key: isize, state: Rc<T>) -> Option<Rc<T>> {
        let mut entries = self.entries.borrow_mut();
        match entries.iter_mut().find(|(at, _)| *at == key) {
            Some((_, kept)) => Some(std::mem::replace(kept, state)),
            None => {
                entries.push((key, state));
                None
            }
        }
    }

    /// The state of the window `key`, or `None` before it has one and after its last message. No
    /// heap operation.
    pub(crate) fn get(&self, key: isize) -> Option<Rc<T>> {
        let entries = self.entries.borrow();
        entries
            .iter()
            .find(|(at, _)| *at == key)
            .map(|(_, state)| Rc::clone(state))
    }

    /// Takes out the entry of the window `key` when it holds the state at `state`, and hands it
    /// back: a number Windows gave a newer window again keeps that window's state.
    pub(crate) fn remove(&self, key: isize, state: *const T) -> Option<Rc<T>> {
        let mut entries = self.entries.borrow_mut();
        let at = entries
            .iter()
            .position(|(at, kept)| *at == key && std::ptr::eq(Rc::as_ptr(kept), state))?;
        Some(entries.swap_remove(at).1)
    }
}
