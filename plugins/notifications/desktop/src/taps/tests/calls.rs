//! What is read of a call, with no bus.

use framebind_portal::MAX_ACTIVATION_TOKEN_BYTES;
use zbus::message::{Builder, Flags};

use super::super::call::{AppCall, MAX_CALL_BYTES, read_call};
use super::super::line::wants_answer;
use super::*;

const PATH: &str = "/org/example/My_App";

fn call_of(member: &'static str) -> Builder<'static> {
    let call = Message::method_call(PATH, member).and_then(|call| call.interface(APPLICATION));
    call.expect("a call")
}

/// What the app reads of an `ActivateAction` with `body`.
fn read_tap(body: &TapBody) -> Option<AppCall> {
    let call = call_of("ActivateAction").build(body).expect("it encodes");
    read_call(&call, PATH)
}

fn along(token: impl Into<Value<'static>>) -> Along {
    Along::from([
        ("desktop-startup-id", Value::from("other")),
        ("activation-token", token.into()),
    ])
}

#[test]
fn a_path_is_made_from_the_id() {
    assert_eq!(object_path(APP_ID), PATH);
    assert_eq!(object_path("a.b_c.D"), "/a/b_c/D");
}

#[test]
fn a_tap_is_two_numbers() {
    for target in [(0, 0), (23, u32::MAX)] {
        let read = read_tap(&tap_body(ACTION, target));
        let expected = AppCall::Tap {
            target,
            token: None,
        };
        assert_eq!(read, Some(expected));
    }
}

#[test]
fn an_id_out_of_range_is_refused() {
    for id in [24, u32::MAX] {
        assert_eq!(read_tap(&tap_body(ACTION, (id, 0_u32))), None);
    }
}

#[test]
fn another_action_is_refused() {
    for action in ["", "quit", "app.framebind-notice", "framebind-notice\u{e9}"] {
        assert_eq!(
            read_tap(&tap_body(action, (1_u32, 2_u32))),
            None,
            "{action}"
        );
    }
}

#[test]
fn a_target_of_another_type_is_refused() {
    let good = || Value::from((1_u32, 2_u32));
    let targets = [
        Value::from((1_i32, 2_i32)),
        Value::from((1_u64, 2_u64)),
        Value::from((1_u32, "2")),
        Value::from((1_u32,)),
        Value::from((1_u32, 2_u32, 3_u32)),
        Value::from(1_u32),
        Value::from("1;2"),
        Value::from(vec![1_u32, 2_u32]),
        Value::Value(Box::new(good())),
    ];
    for target in targets {
        let shown = target.value_signature().to_string();
        assert_eq!(read_tap(&tap_body(ACTION, target)), None, "{shown}");
    }
    for targets in [vec![], vec![good(), good()]] {
        assert_eq!(read_tap(&(ACTION, targets, Along::new())), None);
    }
}

#[test]
fn open_is_refused() {
    let files = vec!["file:///etc/passwd"];
    let call = call_of("Open").build(&(files, Along::new()));
    assert_eq!(read_call(&call.expect("it encodes"), PATH), None);
    let call = call_of("Get").build(&(APPLICATION, "Actions"));
    assert_eq!(read_call(&call.expect("it encodes"), PATH), None);
}

#[test]
fn a_call_to_another_object_is_refused() {
    let body = tap_body(ACTION, (1_u32, 2_u32));
    let read = |path: &'static str, interface: Option<&'static str>| {
        let mut call = Message::method_call(path, "ActivateAction").expect("a call");
        if let Some(interface) = interface {
            call = call.interface(interface).expect("a name");
        }
        read_call(&call.build(&body).expect("it encodes"), PATH)
    };
    assert!(read(PATH, Some(APPLICATION)).is_some());
    assert!(read("/", Some(APPLICATION)).is_none());
    assert!(read("/org/example/My_App/window/1", Some(APPLICATION)).is_none());
    assert!(read(PATH, Some("org.gtk.Actions")).is_none());
    assert!(read(PATH, None).is_none());
}

#[test]
fn a_body_of_another_form_is_refused() {
    let without_along = (ACTION, vec![Value::from((1_u32, 2_u32))]);
    let call = call_of("ActivateAction").build(&without_along);
    assert_eq!(read_call(&call.expect("it encodes"), PATH), None);
    let call = call_of("ActivateAction").build(&());
    assert_eq!(read_call(&call.expect("it encodes"), PATH), None);
    let call = call_of("Activate").build(&"a text");
    assert_eq!(read_call(&call.expect("it encodes"), PATH), None);
}

/// Nobody would look for its token: the app is told nothing.
#[test]
fn an_activate_brings_nothing() {
    let call = call_of("Activate").build(&along("token"));
    let read = read_call(&call.expect("it encodes"), PATH);
    assert_eq!(read, Some(AppCall::Opened));
}

#[test]
fn a_token_that_is_no_text_is_dropped() {
    let read = |token: Value<'static>| {
        let body = (ACTION, vec![Value::from((1_u32, 2_u32))], along(token));
        read_tap(&body)
    };
    let tap = |token: Option<&str>| {
        Some(AppCall::Tap {
            target: (1, 2),
            token: token.map(str::to_owned),
        })
    };
    assert_eq!(read(Value::from("token")), tap(Some("token")));
    assert_eq!(read(Value::from(7_u32)), tap(None));
}

#[test]
fn a_long_call_is_refused_whole() {
    let read = |token_len: usize| {
        let token = along("t".repeat(token_len));
        let body = (ACTION, vec![Value::from((1_u32, 2_u32))], token);
        read_tap(&body)
    };
    assert!(read(MAX_ACTIVATION_TOKEN_BYTES + 1).is_some(), "it is read");
    assert!(read(MAX_CALL_BYTES - 200).is_some());
    assert!(read(MAX_CALL_BYTES).is_none());
}

/// The bus drops an answer that nobody asked for, so nothing on it shows this.
#[test]
fn a_caller_that_wants_no_answer_gets_none() {
    let call = |flags: Option<Flags>| {
        let mut call = call_of("Activate");
        if let Some(flags) = flags {
            call = call.with_flags(flags).expect("a call has flags");
        }
        call.build(&Along::new()).expect("it encodes")
    };
    assert!(wants_answer(&call(None)));
    assert!(wants_answer(&call(Some(Flags::NoAutoStart))));
    assert!(!wants_answer(&call(Some(Flags::NoReplyExpected))));
}
