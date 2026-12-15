//! `TestNative::install_with`: answers set before the install answer the calls held from the
//! root's build.

use super::*;

/// O-27: a call made while the root was built is answered by an answer set through
/// `install_with`, with no reply by hand.
#[test]
fn install_with_answers_the_calls_held_from_the_build() {
    let seen = seen();
    let s = record(&seen);
    let mut app = app_building(move || {
        ECHO.call(3, vec![1, 2], s);
    });
    assert!(app.plugin_work_pending(), "the call is held");
    let native = TestNative::install_with(&mut app, |native| {
        native.answer("test.echo", |method, payload| {
            let mut reply = payload.to_vec();
            reply.push(u8::try_from(method).expect("a small method"));
            Ok(reply)
        });
    });
    assert_eq!(
        native.take(),
        [call(1, "test.echo", 3, false, &[1, 2])],
        "the held call is sent and recorded"
    );
    assert!(app.deliver_plugin(), "its answer is delivered");
    assert_eq!(*seen.borrow(), [ok(&[1, 2, 3])]);
}

/// `install_with` answers only the channels it was given: a held call on another channel is
/// recorded and waits, as with `install`.
#[test]
fn install_with_leaves_other_channels_unanswered() {
    let seen = seen();
    let s = record(&seen);
    let mut app = app_building(move || {
        SECRET.call(1, vec![9], s);
    });
    let native = TestNative::install_with(&mut app, |native| {
        native.answer("test.echo", |_, _| Ok(vec![0]));
    });
    assert_eq!(native.take(), [call(1, "test.secret", 1, true, &[9])]);
    assert!(!app.deliver_plugin(), "nothing answered");
    assert!(seen.borrow().is_empty());
}
