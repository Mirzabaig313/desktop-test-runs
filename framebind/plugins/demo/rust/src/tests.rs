use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::plugin::{Outgoing, PermissionState, TestNative, Writer};
use framebind_core::{App, BuildCx, TextPainter, create_scope};
use framebind_text::Font;

use super::*;

const FONT: &[u8] =
    include_bytes!("../../../../crates/framebind-text/tests/fixtures/MPLUS1p-Latin.ttf");

/// A real app with a bare root.
fn app() -> App {
    let font = Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses");
    App::new(TextPainter::new(font), || |cx: &mut BuildCx| cx.element())
}

fn strings(fields: &[&str]) -> Vec<u8> {
    let mut w = Writer::new();
    for f in fields {
        w.str(f);
    }
    w.finish()
}

/// What a callback saw, shared with the test.
fn log<T: 'static>() -> Rc<RefCell<Vec<T>>> {
    Rc::default()
}

fn record<T: 'static>(seen: &Rc<RefCell<Vec<T>>>) -> impl FnOnce(T) + 'static {
    let seen = Rc::clone(seen);
    move |v| seen.borrow_mut().push(v)
}

#[test]
fn device_info_decodes_the_reply() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    native.answer(CHANNEL.name(), |m, p| {
        assert_eq!(m, 1);
        assert!(p.is_empty());
        Ok(strings(&["Pixel", "16", "1.0"]))
    });
    let seen = log();
    let s = record(&seen);
    app.update(|| device_info(s));
    assert!(seen.borrow().is_empty(), "not before delivery");
    assert!(app.deliver_plugin());
    assert_eq!(
        *seen.borrow(),
        [Ok(DeviceInfo {
            model: "Pixel".into(),
            os_version: "16".into(),
            app_version: "1.0".into(),
        })]
    );
}

#[test]
fn a_truncated_or_oversized_device_info_is_a_bad_message() {
    let long = "x".repeat(257);
    let mut trailing = strings(&["Pixel", "16", "1.0"]);
    trailing.push(0);
    let mut cut = strings(&["Pixel", "16", "1.0"]);
    cut.pop();
    let replies = [
        strings(&["Pixel", "16"]),
        cut,
        trailing,
        strings(&["Pixel", &long, "1.0"]),
        // Not UTF-8.
        {
            let mut w = Writer::new();
            w.bytes(&[0xff]).str("16").str("1.0");
            w.finish()
        },
    ];
    for reply in replies {
        let mut app = app();
        let native = TestNative::install(&mut app);
        native.answer(CHANNEL.name(), move |_, _| Ok(reply.clone()));
        let seen = log();
        let s = record(&seen);
        app.update(|| device_info(s));
        app.deliver_plugin();
        assert_eq!(*seen.borrow(), [Err(PluginError::BadMessage)]);
    }

    // 256 bytes is still fine.
    let mut app = app();
    let native = TestNative::install(&mut app);
    let edge = "y".repeat(256);
    let e = edge.clone();
    native.answer(CHANNEL.name(), move |_, _| Ok(strings(&[&e, "16", "1.0"])));
    let seen = log();
    let s = record(&seen);
    app.update(|| device_info(s));
    app.deliver_plugin();
    assert_eq!(seen.borrow()[0].as_ref().map(|i| i.model.len()), Ok(256));
}

#[test]
fn fail_surfaces_the_plugin_error() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    native.answer(CHANNEL.name(), |m, _| {
        assert_eq!(m, 2);
        Err(PluginError::Plugin {
            code: 7,
            message: "demo failure".into(),
        })
    });
    let seen = log();
    let s = record(&seen);
    app.update(|| fail(s));
    app.deliver_plugin();
    assert_eq!(
        *seen.borrow(),
        [Err(PluginError::Plugin {
            code: 7,
            message: "demo failure".into(),
        })]
    );
    assert_eq!(
        format!("{:?}", seen.borrow()[0].as_ref().unwrap_err()),
        r#"Plugin { code: 7, message: "demo failure" }"#
    );

    // An unexpected payload on a reply that carries none is a bad message.
    native.answer(CHANNEL.name(), |_, _| Ok(vec![1]));
    let again = log();
    let s = record(&again);
    app.update(|| fail(s));
    app.deliver_plugin();
    assert_eq!(*again.borrow(), [Err(PluginError::BadMessage)]);
}

#[test]
fn slow_sends_its_duration_and_cancel_reaches_the_native_side() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let seen = log();
    let s = record(&seen);
    let handle = app.update(|| slow(5_000, s));
    let sent = native.take();
    let [
        Outgoing::Call {
            id,
            channel,
            method,
            sensitive,
            payload,
        },
    ] = sent.as_slice()
    else {
        panic!("one call: {sent:?}");
    };
    assert_eq!(
        (*channel, *method, *sensitive),
        ("framebind.demo", 3, false)
    );
    assert_eq!(payload.as_slice(), 5_000_u32.to_le_bytes());
    let id = *id;

    app.update(|| handle.cancel());
    assert_eq!(
        native.take(),
        [Outgoing::Cancel {
            id,
            channel: "framebind.demo"
        }]
    );
    // A late reply is dropped: the callback never runs.
    app.plugin_bridge().reply(id, Ok(Vec::new()));
    app.deliver_plugin();
    assert!(seen.borrow().is_empty());

    // Uncancelled, an empty reply is Ok.
    let done = log();
    let s = record(&done);
    app.update(|| slow(0, s));
    let Some(Outgoing::Call { id, .. }) = native.take().pop() else {
        panic!("a call");
    };
    app.plugin_bridge().reply(id, Ok(Vec::new()));
    app.deliver_plugin();
    assert_eq!(*done.borrow(), [Ok(())]);
}

#[test]
fn ticks_arrive_only_while_listening() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let tick = |s: u64| {
        let mut w = Writer::new();
        w.u64(s);
        w.finish()
    };
    assert!(
        !bridge.event("framebind.demo", 1, tick(1)),
        "nobody listens yet"
    );

    let ticks: Rc<RefCell<Vec<u64>>> = log();
    let t = Rc::clone(&ticks);
    let scope = app.update(|| create_scope(None));
    app.update(|| scope.run(|| on_tick(move |s| t.borrow_mut().push(s))));
    assert_eq!(
        native.take(),
        [Outgoing::Listen {
            channel: "framebind.demo"
        }]
    );

    assert!(bridge.event("framebind.demo", 1, tick(1)));
    assert!(bridge.event("framebind.demo", 1, tick(2)));
    // Another event, and a tick that does not decode, are skipped.
    assert!(bridge.event("framebind.demo", 2, tick(9)));
    assert!(bridge.event("framebind.demo", 1, vec![1, 2]));
    app.deliver_plugin();
    assert_eq!(*ticks.borrow(), [1, 2]);

    app.update(|| scope.dispose());
    assert_eq!(
        native.take(),
        [Outgoing::Unlisten {
            channel: "framebind.demo"
        }]
    );
    assert!(
        !bridge.event("framebind.demo", 1, tick(3)),
        "nobody listens"
    );
    app.deliver_plugin();
    assert_eq!(*ticks.borrow(), [1, 2]);
}

#[test]
fn the_channel_is_declared_as_the_manifest_says() {
    let manifest = include_str!("../Cargo.toml");
    assert_eq!(CHANNEL.name(), "framebind.demo");
    assert!(manifest.contains(&format!("channel = \"{}\"", CHANNEL.name())));
    assert!(manifest.contains("sensitive = false"));
    assert!(manifest.contains(&format!("max-message = {DEFAULT_MESSAGE_LIMIT}")));
}

/// The limit `Channel::new` starts with, which `CHANNEL` keeps: `Channel` has no getter for it.
const DEFAULT_MESSAGE_LIMIT: usize = 1 << 20;

#[test]
fn the_channel_is_not_sensitive_and_takes_one_mebibyte() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let seen = log();
    let (at_limit, over_limit) = (record(&seen), record(&seen));
    app.update(|| {
        CHANNEL.call(DEVICE_INFO, vec![0; DEFAULT_MESSAGE_LIMIT], |r| {
            at_limit(r.map(|_| ()))
        });
        CHANNEL.call(DEVICE_INFO, vec![0; DEFAULT_MESSAGE_LIMIT + 1], |r| {
            over_limit(r.map(|_| ()))
        });
    });
    app.deliver_plugin();
    let sent = native.take();
    let [
        Outgoing::Call {
            sensitive, payload, ..
        },
    ] = sent.as_slice()
    else {
        panic!("only the message at the limit is sent");
    };
    assert!(!sensitive);
    assert_eq!(payload.len(), DEFAULT_MESSAGE_LIMIT);
    assert_eq!(*seen.borrow(), [Err(PluginError::TooLarge)]);
}

/// Each state's reply byte, as the Kotlin half writes it, read back to the state; `access` asks
/// with `false` and `request_access` with `true`, on method 4.
#[test]
fn notification_access_decodes_each_state() {
    let states = [
        PermissionState::Granted,
        PermissionState::Denied,
        PermissionState::Blocked,
        PermissionState::NotDeclared,
    ];
    for state in states {
        for ask in [false, true] {
            let mut app = app();
            let native = TestNative::install(&mut app);
            native.answer(CHANNEL.name(), move |m, p| {
                assert_eq!(m, 4);
                assert_eq!(p, [u8::from(ask)]);
                Ok(vec![state.to_wire()])
            });
            let seen = log();
            let s = record(&seen);
            if ask {
                app.update(|| request_access(s));
            } else {
                app.update(|| access(s));
            }
            app.deliver_plugin();
            assert_eq!(*seen.borrow(), [Ok(state)]);
        }
    }
}

#[test]
fn a_bad_state_reply_is_a_bad_message() {
    for reply in [vec![], vec![0], vec![5], vec![1, 0]] {
        let mut app = app();
        let native = TestNative::install(&mut app);
        native.answer(CHANNEL.name(), move |_, _| Ok(reply.clone()));
        let seen = log();
        let s = record(&seen);
        app.update(|| request_access(s));
        app.deliver_plugin();
        assert_eq!(*seen.borrow(), [Err(PluginError::BadMessage)]);
    }
}
