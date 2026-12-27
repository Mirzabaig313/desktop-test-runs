//! The request reader against the shared vectors: every valid line, and every refused one with its
//! refusal, which includes the lines with two faults.

use framebind_core::plugin::PluginError;
use framebind_test::wire_vectors::Vector;

use crate::platform::request::Request;
use crate::tests::vectors::{bytes, is_reply, method_of, request_fields, vectors};
use crate::wire::Switches;

/// What a request that was read holds, in the form of a line's fields.
fn fields_of(request: &Request) -> crate::tests::vectors::RequestFields {
    let of = |switches: Option<Switches>, name: Option<&str>, secret: Option<&[u8]>| {
        crate::tests::vectors::RequestFields {
            switches,
            name: name.map(str::to_owned),
            secret: secret.map(<[u8]>::to_vec),
        }
    };
    match request {
        Request::Put {
            switches,
            name,
            secret,
        } => of(Some(*switches), Some(name), Some(secret.expose())),
        Request::Get { switches, name } => of(Some(*switches), Some(name), None),
        Request::Delete { name } => of(None, Some(name), None),
        Request::Clear => of(None, None, None),
        Request::Security { switches } | Request::Unlock { switches } => {
            of(Some(*switches), None, None)
        }
    }
}

#[test]
fn every_valid_request_is_read() {
    let (valid, _) = vectors();
    let requests: Vec<&Vector> = valid.iter().filter(|line| !is_reply(line)).collect();
    assert_eq!(requests.len(), 24, "every request line is read");
    for line in requests {
        let read = Request::read(method_of(line.name), bytes(line.hex).into())
            .unwrap_or_else(|error| panic!("{error:?}: {}", line.line));
        assert_eq!(
            fields_of(&read),
            request_fields(line.fields),
            "{}",
            line.line
        );
        assert_eq!(read.check(), Ok(()), "{}", line.line);
    }
}

#[test]
fn every_refused_request_has_its_refusal() {
    let (_, invalid) = vectors();
    let requests: Vec<&Vector> = invalid.iter().filter(|line| !is_reply(line)).collect();
    assert!(requests.len() > 80, "every request line is read");
    for line in requests {
        let refusal = match Request::read(method_of(line.name), bytes(line.hex).into()) {
            Err(PluginError::BadMessage) => "BadMessage".to_owned(),
            Err(other) => panic!("{other:?}: {}", line.line),
            Ok(request) => match request.check() {
                Err(code) => format!("{code:?}"),
                Ok(()) => panic!("it is taken: {}", line.line),
            },
        };
        assert_eq!(refusal, line.reason, "{}", line.line);
    }
}

#[test]
fn an_unknown_method_is_no_request() {
    for method in [0, 7, u32::MAX] {
        let read = Request::read(method, vec![1].into()).map(drop);
        assert_eq!(read, Err(PluginError::UnknownMethod));
    }
}
