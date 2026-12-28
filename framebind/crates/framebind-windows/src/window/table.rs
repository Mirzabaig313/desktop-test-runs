//! Finds the state of a window by its handle.
//!
//! `GWLP_USERDATA` is not used for this: any process of the session can write it with
//! `SetWindowLongPtrW`, and the window procedure would follow it as a pointer.
//!
//! The table is borrowed only to find, add or remove an entry, since the window procedure can run
//! again inside the calls it makes. A removed state is returned, so it is dropped after the borrow
//! has ended.

use std::cell::RefCell;
use std::rc::Rc;

/// The states of one thread's windows. An entry goes at its window's last message.
pub(crate) struct WindowTable<T> {
    entries: RefCell<Vec<(isize, Rc<T>)>>,
}

impl<T> WindowTable<T> {
    pub(crate) const fn new() -> WindowTable<T> {
        WindowTable {
            entries: RefCell::new(Vec::new()),
        }
    }

    /// Returns the state `key` had before, for the caller to drop.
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

    /// `None` before the window has a state and after its last message.
    pub(crate) fn get(&self, key: isize) -> Option<Rc<T>> {
        let entries = self.entries.borrow();
        entries
            .iter()
            .find(|(at, _)| *at == key)
            .map(|(_, state)| Rc::clone(state))
    }

    /// Removes the entry only if it still holds `state`: Windows may have given the handle to a
    /// newer window.
    pub(crate) fn remove(&self, key: isize, state: *const T) -> Option<Rc<T>> {
        let mut entries = self.entries.borrow_mut();
        let at = entries
            .iter()
            .position(|(at, kept)| *at == key && std::ptr::eq(Rc::as_ptr(kept), state))?;
        Some(entries.swap_remove(at).1)
    }
}
