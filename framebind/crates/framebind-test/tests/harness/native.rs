//! `with_native`, `install_native` and two apps on one thread.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::plugin::Channel;
use framebind_core::{BuildCx, Role, Semantics, signal};
use framebind_test::{Finder, TestApp, TestNative};

use crate::support::{button, item, screen};

const CHANNEL: Channel = Channel::plain("app.harness");

/// Adds 41 to the first byte, for a channel the native side answers.
fn answer_with_the_byte_plus_41(native: &TestNative) {
    native.answer(CHANNEL.name(), |method, payload| {
        assert_eq!(method, 7);
        Ok(vec![payload[0] + 41])
    });
}

/// Where a reply landed: `Some(byte)` for an answer, and `None` before one.
type Reply = Rc<Cell<Option<u8>>>;

#[test]
fn with_native_answers_a_call_from_the_build() {
    let reply = Reply::default();
    let seen = reply.clone();
    let (app, native) = TestApp::with_native(
        move || {
            CHANNEL.call(7, vec![1], move |r| {
                seen.set(r.ok().map(|p| p.into_vec()[0]));
            });
            |cx: &mut BuildCx| cx.element()
        },
        answer_with_the_byte_plus_41,
    );
    assert_eq!(
        reply.get(),
        Some(42),
        "answered, and delivered by the frame"
    );
    assert_eq!(native.take().len(), 1, "the call was recorded");
    assert!(app.now_ns() > 0);
}

#[test]
fn install_native_answers_a_call_made_after_it() {
    let reply = Reply::default();
    let seen = reply.clone();
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let seen = seen.clone();
            let ask = button(cx, "Ask", (20.0, 100.0), (120.0, 48.0), move || {
                let seen = seen.clone();
                CHANNEL.call(7, vec![1], move |r| {
                    seen.set(r.ok().map(|p| p.into_vec()[0]));
                });
            });
            screen(cx, &[ask])
        }
    });
    let native = app.install_native(answer_with_the_byte_plus_41);
    app.tap(&Finder::label("Ask"));
    assert_eq!(reply.get(), None, "a frame delivers the answer");
    app.frame();
    assert_eq!(reply.get(), Some(42));
    assert_eq!(native.take().len(), 1);
}

/// An app with a button whose label counts its taps.
fn counter() -> TestApp {
    TestApp::new(|| {
        let taps = signal(0_u32);
        move |cx: &mut BuildCx| {
            let button = item(cx, Semantics::default(), (20.0, 100.0), (120.0, 48.0));
            cx.bind_semantics(button, move || Semantics {
                role: Role::Button,
                label: Some(format!("Count {}", taps.get())),
                ..Semantics::default()
            });
            cx.on_tap(button, move || taps.update(|n| *n += 1));
            screen(cx, &[button])
        }
    })
}

#[test]
fn a_tap_changes_only_its_own_apps_tree() {
    let mut first = counter();
    let mut second = counter();
    assert!(second.shows(&Finder::label("Count 0")));
    first.tap(&Finder::label("Count 0"));
    assert!(first.shows(&Finder::label("Count 1")));
    // The second app's tree is its own: the first app's later build did not replace it.
    assert!(second.shows(&Finder::label("Count 0")));
    assert!(!second.shows(&Finder::label("Count 1")));
    second.tap(&Finder::label("Count 0"));
    second.tap(&Finder::label("Count 1"));
    assert!(second.shows(&Finder::label("Count 2")));
    assert!(first.shows(&Finder::label("Count 1")));
}
