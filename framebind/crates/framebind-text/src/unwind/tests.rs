//! `drop_panic_payload`: a payload whose `Drop` panics, once or twice over, does not unwind out
//! of it; a plain payload is dropped.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::drop_panic_payload;
use crate::test_support::Bomb;

/// Counts its drops.
struct Counted(Arc<AtomicUsize>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn a_payload_whose_drop_panics_does_not_unwind_out() {
    let dropped = catch_unwind(|| drop_panic_payload(Box::new(Bomb::new())));
    assert!(dropped.is_ok());
}

#[test]
fn a_payload_whose_drop_panics_with_a_payload_that_panics_too_does_not_unwind_out() {
    let nested = Bomb::nested();
    let dropped = catch_unwind(AssertUnwindSafe(|| drop_panic_payload(Box::new(nested))));
    assert!(dropped.is_ok());
}

#[test]
fn a_plain_payload_is_dropped_once() {
    let drops = Arc::new(AtomicUsize::new(0));
    drop_panic_payload(Box::new(Counted(Arc::clone(&drops))));
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}
