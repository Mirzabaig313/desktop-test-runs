//! `FilePicker::pick` from a worker thread, with `TestNative` as the platform half: a picked
//! file, a closed picker, a second pick, a missing half, a cancel, a closed bridge, every error
//! code, the request on the wire, and what `Debug` shows.

use framebind_core::plugin::{CancelToken, PluginError};
use framebind_test::TestApp;

use super::{
    HANG_GUARD, answering, calls, cancels, closed_reply, code, failing, fields, pick_and_wait,
    pick_on_worker, picker_with, reply_with, silent_picker,
};
use crate::{FilePicker, MAX_MESSAGE_BYTES, PickError, PickOptions};

#[test]
fn a_picked_file_arrives_with_name_and_type() {
    let reply = reply_with("report.pdf", "application/pdf", b"%PDF-1.7");
    let (_app, native, picker) = picker_with(answering(reply));
    let file = pick_and_wait(&picker)
        .expect("a reply")
        .expect("a picked file");
    assert_eq!(
        fields(&file),
        (
            "report.pdf".to_owned(),
            "application/pdf".to_owned(),
            b"%PDF-1.7".to_vec()
        )
    );
    let sent = calls(&native.take());
    assert_eq!(sent.len(), 1);
    assert!(sent[0].1, "the call is sensitive");
    let bytes = file.into_bytes();
    assert_eq!(bytes.as_slice(), b"%PDF-1.7");
}

#[test]
fn a_closed_picker_is_none() {
    let (_app, _native, picker) = picker_with(answering(closed_reply()));
    assert!(matches!(pick_and_wait(&picker), Ok(None)));
}

#[test]
fn a_second_pick_is_busy() {
    // The platform half runs one pick at a time: the first stays open while the second is
    // answered code 4 (BUSY).
    let (app, native, picker, announced) = silent_picker();
    let token = CancelToken::new();
    let first = pick_on_worker(&picker, PickOptions::new(), &token);
    announced
        .recv_timeout(HANG_GUARD)
        .expect("the first call is sent");
    let second = pick_on_worker(&picker, PickOptions::new(), &token);
    announced
        .recv_timeout(HANG_GUARD)
        .expect("the second call is sent");
    let sent = calls(&native.take());
    assert_eq!(sent.len(), 2);
    let bridge = app.app().plugin_bridge();
    // The calls' order on the wire is the scheduler's: answer the later id as the second.
    let (first_id, second_id) = (sent[0].0.min(sent[1].0), sent[0].0.max(sent[1].0));
    bridge.reply(second_id, Err(code(4)));
    bridge.reply(first_id, Ok(closed_reply()));
    let results = [
        first.recv_timeout(HANG_GUARD).expect("the first ends"),
        second.recv_timeout(HANG_GUARD).expect("the second ends"),
    ];
    let busy = results
        .iter()
        .filter(|r| matches!(r, Err(PickError::Busy)))
        .count();
    let closed = results.iter().filter(|r| matches!(r, Ok(None))).count();
    assert_eq!((busy, closed), (1, 1), "{results:?}");
    // A queue on the way that is full is the same answer.
    let (_app, _native, picker) = picker_with(failing(PluginError::Busy));
    assert!(matches!(pick_and_wait(&picker), Err(PickError::Busy)));
}

#[test]
fn no_half_answers_unavailable() {
    // No platform half is registered, as on a platform with no half of this plugin.
    let mut app = TestApp::bare();
    let picker = app.update(FilePicker::new);
    assert!(matches!(
        pick_and_wait(&picker),
        Err(PickError::Unavailable)
    ));
}

#[test]
fn a_cancelled_pick_answers_cancelled() {
    // A token cancelled before the pick sends nothing.
    let (_app, native, picker) = picker_with(answering(closed_reply()));
    let token = CancelToken::new();
    token.cancel();
    let result = pick_on_worker(&picker, PickOptions::new(), &token)
        .recv_timeout(HANG_GUARD)
        .expect("the pick ends");
    assert!(matches!(result, Err(PickError::Cancelled)), "{result:?}");
    assert_eq!(native.take(), []);
    // A cancel while the picker is open ends the wait and tells the platform half.
    let (_app, native, picker, announced) = silent_picker();
    let token = CancelToken::new();
    let result = pick_on_worker(&picker, PickOptions::new(), &token);
    announced
        .recv_timeout(HANG_GUARD)
        .expect("the call is sent");
    token.cancel();
    let result = result.recv_timeout(HANG_GUARD).expect("the pick ends");
    assert!(matches!(result, Err(PickError::Cancelled)), "{result:?}");
    let sent = native.take();
    let id = calls(&sent)[0].0;
    assert_eq!(cancels(&sent), [id], "the platform half is told to stop");
}

#[test]
fn a_closed_bridge_is_closed() {
    let (app, native, picker) = picker_with(answering(closed_reply()));
    app.app().plugin_bridge().close();
    assert!(matches!(pick_and_wait(&picker), Err(PickError::Closed)));
    assert_eq!(native.take(), []);
    let (app, _native, picker, announced) = silent_picker();
    let result = pick_on_worker(&picker, PickOptions::new(), &CancelToken::new());
    announced
        .recv_timeout(HANG_GUARD)
        .expect("the call is sent");
    app.app().plugin_bridge().close();
    let result = result.recv_timeout(HANG_GUARD).expect("the pick ends");
    assert!(matches!(result, Err(PickError::Closed)), "{result:?}");
}

#[test]
fn every_platform_answer_maps_to_its_error() {
    let cases = [
        (code(1), PickError::TooLarge),
        (code(2), PickError::Unreadable),
        (code(3), PickError::BadType),
        (code(4), PickError::Busy),
        (code(5), PickError::Cancelled),
        (code(0), PickError::Unreadable),
        (code(6), PickError::Unreadable),
        (code(-1), PickError::Unreadable),
        (PluginError::TooLarge, PickError::TooLarge),
        (PluginError::UnknownMethod, PickError::Unreadable),
        (PluginError::BadMessage, PickError::Unreadable),
        (PluginError::TimedOut, PickError::Unreadable),
        (PluginError::Missing, PickError::Unavailable),
        (PluginError::HostGone, PickError::Closed),
    ];
    for (answer, expected) in cases {
        let (_app, _native, picker) = picker_with(failing(answer.clone()));
        let result = pick_and_wait(&picker).map(|file| file.is_some());
        assert_eq!(result, Err(expected), "{answer:?}");
    }
}

#[test]
fn a_reply_past_the_limit_is_too_large() {
    let (_app, _native, picker) = picker_with(answering(vec![0; MAX_MESSAGE_BYTES + 1]));
    assert!(matches!(pick_and_wait(&picker), Err(PickError::TooLarge)));
}

#[test]
fn the_request_carries_the_types() {
    let (_app, native, picker) = picker_with(answering(closed_reply()));
    let options = PickOptions::new()
        .with_types(&["image/*", "application/pdf"])
        .expect("valid types");
    let result = pick_on_worker(&picker, options, &CancelToken::new())
        .recv_timeout(HANG_GUARD)
        .expect("the pick ends");
    assert!(matches!(result, Ok(None)));
    let sent = calls(&native.take());
    let mut expected = vec![1, 2, 0, 0, 0, 7, 0, 0, 0];
    expected.extend_from_slice(b"image/*");
    expected.extend_from_slice(&[15, 0, 0, 0]);
    expected.extend_from_slice(b"application/pdf");
    assert_eq!(sent[0].2, expected);
}

#[test]
fn picked_file_debug_prints_lengths() {
    let reply = reply_with("secret-name.txt", "text/x-secret", b"secret-bytes");
    let (_app, _native, picker) = picker_with(answering(reply));
    let file = pick_and_wait(&picker).expect("a reply").expect("a file");
    let shown = format!("{file:?}");
    assert!(shown.contains("name_len: 15"), "{shown}");
    assert!(shown.contains("type_len: 13"), "{shown}");
    assert!(shown.contains("bytes_len: 12"), "{shown}");
    assert!(!shown.contains("secret"), "{shown}");
    assert!(!shown.contains("text"), "{shown}");
}

#[test]
fn the_picker_debug_shows_its_channel() {
    let (_app, _native, picker) = picker_with(answering(closed_reply()));
    assert_eq!(
        format!("{picker:?}"),
        "FilePicker { channel: \"framebind.file_picker\" }"
    );
}

#[test]
fn the_picker_is_clone_send_and_sync() {
    fn shareable<T: Clone + Send + Sync + 'static>(_: &T) {}
    let (_app, _native, picker) = picker_with(answering(closed_reply()));
    shareable(&picker);
}

#[test]
#[should_panic(expected = "outside Runtime::enter")]
fn the_picker_panics_outside_the_runtime() {
    let _ = FilePicker::new();
}
