//! The delegate's methods, sent as UIKit sends them, with no picker.

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::NSObject;
use objc2::{MainThreadMarker, msg_send};
use objc2_foundation::{NSArray, NSURL, ns_string};

use super::super::system::{Delegate, attach, picker_of};
use super::{is_closed, is_failed, shown_answer};
use crate::outcome::{Outcome, OutcomeWait};

fn delegate() -> (Retained<Delegate>, OutcomeWait) {
    let (answer, wait) = shown_answer();
    // SAFETY: the delegate is made, used and let go on this one thread, and it touches nothing of
    // UIKit's, whose main thread the marker is for.
    let mtm = unsafe { MainThreadMarker::new_unchecked() };
    (Delegate::new(mtm, answer), wait)
}

/// Sends the delegate one of the three messages.
fn send(delegate: &Delegate, message: &str) {
    let sender = NSObject::new();
    let url = NSURL::fileURLWithPath(ns_string!("/tmp/a"));
    let urls = NSArray::from_retained_slice(&[url]);
    // SAFETY: each selector with the arguments its header declares; the methods read no sender.
    unsafe {
        match message {
            "picked" => {
                msg_send![delegate, documentPicker: &*sender, didPickDocumentsAtURLs: &*urls]
            }
            "cancelled" => msg_send![delegate, documentPickerWasCancelled: &*sender],
            _ => msg_send![delegate, presentationControllerDidDismiss: &*sender],
        }
    }
}

#[test]
fn the_first_message_is_the_end() {
    let messages = ["picked", "cancelled", "dismissed"];
    for first in messages {
        for second in messages {
            let (delegate, wait) = delegate();
            send(&delegate, first);
            send(&delegate, second);
            drop(delegate);
            let outcome = wait.wait();
            let is_picked = matches!(outcome, Outcome::Picked(_));
            assert_eq!(is_picked, first == "picked", "{first}, {second}");
            assert_eq!(is_closed(&outcome), first != "picked", "{first}, {second}");
        }
    }
}

#[test]
fn a_delegate_let_go_ends_the_pick() {
    let (delegate, wait) = delegate();
    drop(delegate);
    assert!(is_closed(&wait.wait()));
}

#[test]
fn no_url_is_a_failure() {
    let (delegate, wait) = delegate();
    let sender = NSObject::new();
    let urls = NSArray::<NSURL>::new();
    // SAFETY: as in `send`.
    let () =
        unsafe { msg_send![&delegate, documentPicker: &*sender, didPickDocumentsAtURLs: &*urls] };
    assert!(is_failed(&wait.wait()));
}

/// Checks that a picker that never showed is let go, and then ends its pick. A picker is UIKit's
/// own object, which only the main thread may make: no test thread of a harness is it, so
/// `tests/document_picker/main.rs` calls this. It shows nothing and has no window.
pub(crate) fn check_a_picker_let_go(mtm: MainThreadMarker) {
    let (answer, wait) = shown_answer();
    autoreleasepool(|_| {
        let picker = picker_of(mtm, &[]);
        // The one hold of the delegate that lasts is the picker's.
        autoreleasepool(|_| attach(&picker, &Delegate::new(mtm, answer)));
        assert!(picker.delegate().is_some(), "the picker owns its delegate");
    });
    assert!(is_closed(&wait.wait()));
}

#[test]
#[ignore = "needs the main thread: tests/document_picker runs it"]
fn a_picker_let_go_ends_its_pick() {
    check_a_picker_let_go(MainThreadMarker::new().expect("the main thread"));
}
