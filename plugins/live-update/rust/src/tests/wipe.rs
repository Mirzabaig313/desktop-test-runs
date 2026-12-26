//! The wipe of content that the plugin holds or drops.

use std::cell::Cell;
use std::rc::Rc;

use super::titled_as;
use crate::LiveContent;
use crate::wipe::{Wipe, Wiped};

/// Counts its wipes.
struct Probe(Rc<Cell<u32>>);

impl Wipe for Probe {
    fn wipe(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn a_dropped_value_is_wiped() {
    let wipes = Rc::new(Cell::new(0));
    drop(Wiped::new(Probe(Rc::clone(&wipes))));
    assert_eq!(wipes.get(), 1);
}

#[test]
fn a_replaced_value_is_wiped() {
    let (old, new) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let mut slot = Some(Wiped::new(Probe(Rc::clone(&old))));
    drop(slot.replace(Wiped::new(Probe(Rc::clone(&new)))));
    assert_eq!((old.get(), new.get()), (1, 0));
    drop(slot);
    assert_eq!(new.get(), 1);
}

#[test]
fn wiping_content_clears_every_text() {
    let mut content = LiveContent {
        text: Some("body".to_owned()),
        chip_text: Some("40%".to_owned()),
        ..titled_as("title")
    };
    content.wipe();
    assert!(content.title.is_empty());
    assert!(content.text.as_deref().is_none_or(str::is_empty));
    assert!(content.chip_text.as_deref().is_none_or(str::is_empty));
}
