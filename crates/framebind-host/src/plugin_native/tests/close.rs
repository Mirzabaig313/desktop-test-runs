//! The close of the queue with messages in it: the pump gets each call that waited, in order, and
//! nothing else.

use super::*;

/// The messages the queue still hands over, up to its `None`.
fn handed_over(native: &QueueNative) -> Vec<Vec<u8>> {
    std::iter::from_fn(|| native.wait().map(|bytes| bytes.to_vec())).collect()
}

/// `PLAIN.call(method, payload)`, its answers counted in the cell.
fn call(app: &mut App, method: u32, payload: Vec<u8>) -> Rc<Cell<Vec<PluginError>>> {
    let answers = Rc::new(Cell::new(Vec::new()));
    let record = Rc::clone(&answers);
    app.update(|| {
        PLAIN.call(method, payload, move |r: Result<_, PluginError>| {
            let mut all = record.take();
            all.extend(r.err());
            record.set(all);
        });
    });
    answers
}

#[test]
fn queued_calls_are_handed_over_after_the_close() {
    let (mut app, native) = native_app();
    let answers = [call(&mut app, 7, vec![1]), call(&mut app, 8, vec![2, 3])];
    native.close();
    native.close();
    assert_eq!(
        handed_over(&native),
        [call_bytes(1, 7, &[1]), call_bytes(2, 8, &[2, 3])]
    );
    assert_eq!(native.wait(), None, "each once");
    assert!(!native.bridge().reply(1, Ok(vec![9])), "no reply counts");
    app.deliver_plugin();
    for answers in answers {
        assert_eq!(answers.take(), [PluginError::HostGone], "one answer");
    }
}

#[test]
fn a_call_cancelled_in_the_queue_is_not_handed_over() {
    let (mut app, native) = native_app();
    app.update(|| PLAIN.call(1, vec![1], |_| {}).cancel());
    let _answers = call(&mut app, 2, vec![2]);
    native.close();
    assert_eq!(handed_over(&native), [call_bytes(2, 2, &[2])]);
}

#[test]
fn a_cancel_of_a_taken_call_is_kept() {
    let (mut app, native) = native_app();
    let handle = app.update(|| PLAIN.call(1, vec![1], |_| {}));
    assert!(native.wait().is_some(), "the pump has the call");
    app.update(|| handle.cancel());
    native.close();
    let cancel = handed_over(&native);
    assert_eq!(cancel.len(), 1);
    assert_eq!(cancel[0][..2], [KIND_CANCEL, 1]);
}

#[test]
fn a_listen_is_not_handed_over() {
    let (mut app, native) = native_app();
    app.update(|| {
        let scope = create_root_scope();
        scope.run(|| PLAIN.listen(|_, _| {}));
        scope.dispose();
    });
    native.wake();
    native.close();
    assert_eq!(native.wait(), None);
}

#[test]
fn a_waiting_pump_ends_after_the_last_call() {
    let (mut app, native) = native_app();
    let (thread, taken) = pump(&native);
    let _answers = call(&mut app, 1, vec![1]);
    native.close();
    assert_eq!(taken.recv_timeout(WAIT), Ok(call_bytes(1, 1, &[1])));
    thread.join().expect("the pump ends");
}

/// Nobody takes anything: the close returns all the same, and what waits is wiped at the discard.
#[test]
fn the_close_waits_for_no_pump() {
    let (mut app, native) = native_app();
    let _answers = call(&mut app, 1, vec![1]);
    native.close();
    assert!(format!("{native:?}").contains("queued: 1, queued_bytes: 1"));
    native.discard();
    assert_eq!(native.wait(), None, "a pump that comes back finds nothing");
    assert!(format!("{native:?}").contains("queued: 0, queued_bytes: 0"));
}

#[test]
fn at_most_a_full_queue_is_handed_over() {
    let (mut app, native) = native_app();
    app.update(|| {
        for _ in 0..MAX_QUEUED + 5 {
            PLAIN.call(1, Vec::new(), |_| {});
        }
    });
    native.close();
    assert_eq!(handed_over(&native).len(), MAX_QUEUED);
}
