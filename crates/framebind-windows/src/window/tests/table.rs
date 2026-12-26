//! The table from a window to its state: what a window procedure that runs again inside a call of
//! its own finds there.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use super::super::table::WindowTable;

/// A state whose drop looks in the table, as a window's procedure can while a state goes: a
/// table still borrowed then panics.
struct Probe {
    drops: Rc<Cell<u32>>,
    table: Weak<WindowTable<Probe>>,
    key: isize,
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
        if let Some(table) = self.table.upgrade() {
            drop(table.get(self.key));
        }
    }
}

struct Rig {
    table: Rc<WindowTable<Probe>>,
    drops: Rc<Cell<u32>>,
}

impl Rig {
    fn new() -> Rig {
        Rig {
            table: Rc::new(WindowTable::new()),
            drops: Rc::new(Cell::new(0)),
        }
    }

    fn probe(&self, key: isize) -> Rc<Probe> {
        Rc::new(Probe {
            drops: Rc::clone(&self.drops),
            table: Rc::downgrade(&self.table),
            key,
        })
    }
}

#[test]
fn a_state_is_found_until_it_is_removed() {
    let rig = Rig::new();
    let (one, two) = (rig.probe(1), rig.probe(2));
    assert!(rig.table.insert(1, Rc::clone(&one)).is_none());
    assert!(rig.table.insert(2, Rc::clone(&two)).is_none());
    let found = rig.table.get(1).map(|state| Rc::ptr_eq(&state, &one));
    assert_eq!(found, Some(true));
    assert!(rig.table.get(3).is_none(), "a window with no state");
    let removed = rig.table.remove(1, Rc::as_ptr(&one));
    assert!(removed.is_some_and(|state| Rc::ptr_eq(&state, &one)));
    assert!(rig.table.get(1).is_none());
    assert!(rig.table.get(2).is_some(), "the other window keeps its own");
}

#[test]
fn a_reused_number_keeps_the_new_state() {
    // Windows can give a new window the number of one destroyed before: the old state's owner
    // takes back only its own.
    let rig = Rig::new();
    let (old, new) = (rig.probe(1), rig.probe(1));
    rig.table.insert(1, Rc::clone(&new));
    assert!(rig.table.remove(1, Rc::as_ptr(&old)).is_none());
    let found = rig.table.get(1).map(|state| Rc::ptr_eq(&state, &new));
    assert_eq!(found, Some(true));
}

#[test]
fn a_found_state_can_use_the_table() {
    // A message sent from inside another one: the first is still running.
    let rig = Rig::new();
    let state = rig.probe(1);
    rig.table.insert(1, Rc::clone(&state));
    let running = rig.table.get(1).expect("inserted");
    let again = rig.table.get(1).expect("found inside");
    let other = rig.probe(2);
    rig.table.insert(2, Rc::clone(&other));
    let removed = rig.table.remove(1, Rc::as_ptr(&running));
    assert!(removed.is_some());
    drop((running, again, removed, state));
    assert_eq!(rig.drops.get(), 1);
}

#[test]
fn the_last_reference_drops_outside_the_table() {
    // At the window's last message the table can hold the only reference: the state's drop runs
    // after the table is let go of, so what it does may look in the table.
    let rig = Rig::new();
    let state = rig.probe(1);
    let at = Rc::as_ptr(&state);
    rig.table.insert(1, state);
    drop(rig.table.remove(1, at));
    assert_eq!(rig.drops.get(), 1);
    assert!(rig.table.get(1).is_none());
}

#[test]
fn a_lookup_makes_no_heap_operation() {
    use framebind_host::testing::heap;

    let rig = Rig::new();
    let state = rig.probe(7);
    rig.table.insert(7, Rc::clone(&state));
    let ops = heap::ops_here(|| {
        for _ in 0..100 {
            drop(rig.table.get(7));
        }
    });
    assert_eq!(ops, 0);
}
