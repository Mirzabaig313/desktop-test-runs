//! The queue's two bounds, [`MAX_QUEUED`] calls and [`MAX_QUEUED_BYTES`] of payload. Their
//! Kotlin twins in `PluginExecutors.kt` are compared in `ime/tests/kotlin_twins.rs`.

use super::*;

/// A channel whose calls may carry more than the whole byte budget.
const LARGE: Channel = Channel::plain("a.large").max_message(32 << 20);

/// Calls `LARGE` once with `len` bytes; returns what its callback got, after a delivery.
fn call_large(app: &mut App, len: usize) -> Option<Option<PluginError>> {
    let got = Rc::new(Cell::new(None));
    let record = Rc::clone(&got);
    app.update(|| {
        LARGE.call(0, vec![1; len], move |r: Result<_, PluginError>| {
            record.set(Some(r.err()));
        });
    });
    app.deliver_plugin();
    got.take()
}

#[test]
fn calls_past_the_byte_budget_are_answered_busy() {
    let (mut app, native) = native_app();
    let mib = 1 << 20;
    for _ in 0..MAX_QUEUED_BYTES / mib {
        assert_eq!(call_large(&mut app, mib), None, "fits the budget");
    }
    assert_eq!(
        call_large(&mut app, 1),
        Some(Some(PluginError::Busy)),
        "one byte past the budget"
    );
    assert_eq!(
        call_large(&mut app, 0),
        None,
        "an empty payload counts no bytes"
    );
    // The pump takes one: its bytes leave the budget.
    assert!(native.wait().is_some());
    assert_eq!(call_large(&mut app, mib), None, "room again");
    assert_eq!(call_large(&mut app, 1), Some(Some(PluginError::Busy)));
}

#[test]
fn a_lone_call_larger_than_the_budget_is_queued() {
    let (mut app, native) = native_app();
    assert_eq!(
        call_large(&mut app, MAX_QUEUED_BYTES + 1),
        None,
        "nothing else is queued"
    );
    assert_eq!(call_large(&mut app, 1), Some(Some(PluginError::Busy)));
    assert!(native.wait().is_some());
    assert_eq!(call_large(&mut app, 1), None, "the large call left");
}

#[test]
fn discard_empties_the_byte_budget() {
    let (mut app, native) = native_app();
    assert_eq!(call_large(&mut app, MAX_QUEUED_BYTES), None);
    native.close();
    assert_eq!(
        format!("{native:?}"),
        "QueueNative { queued: 1, queued_bytes: 16777216, closed: true, .. }",
        "the call still waits for the pump"
    );
    native.discard();
    assert_eq!(
        format!("{native:?}"),
        "QueueNative { queued: 0, queued_bytes: 0, closed: true, .. }"
    );
}
