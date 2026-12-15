//! `HttpsError`: its sentences, and the mapping of what the channel or the platform half
//! answers to it, row by row as the plugin's error table says.

use std::error::Error;

use framebind_core::plugin::PluginError;

use super::delivered;
use super::vectors::VECTORS;
use crate::wire::{
    CODE_CONNECT, CODE_IO, CODE_PLATFORM_STORES, CODE_REFUSED, CODE_TIMEOUT, CODE_TLS,
    CODE_TOO_LARGE,
};
use crate::{HttpsError, MAX_BODY_BYTES, RequestFault, wire};

/// What a platform half's error `code` maps to; the message is the half's and never read.
fn from_code(code: i32) -> HttpsError {
    HttpsError::from_plugin(PluginError::Plugin {
        code,
        message: "a fixed message".to_owned(),
    })
}

/// Every variant, once.
fn every_variant() -> [HttpsError; 13] {
    [
        HttpsError::Refused(RequestFault::Url),
        HttpsError::Connect,
        HttpsError::Busy,
        HttpsError::Timeout,
        HttpsError::Tls,
        HttpsError::PlatformStores,
        HttpsError::Io,
        HttpsError::TooLarge,
        HttpsError::Malformed,
        HttpsError::Mismatch,
        HttpsError::Cancelled,
        HttpsError::Closed,
        HttpsError::Unavailable,
    ]
}

#[test]
fn every_error_maps_as_the_table_says() {
    let undecodable = wire::decode_reply(delivered(vec![1]), &[], MAX_BODY_BYTES).map(drop);
    assert_eq!(undecodable, Err(HttpsError::Malformed));
    assert_eq!(
        from_code(6),
        HttpsError::Refused(RequestFault::PlatformHalf)
    );
    assert_eq!(from_code(1), HttpsError::Connect);
    assert_eq!(HttpsError::from_plugin(PluginError::Busy), HttpsError::Busy);
    assert_eq!(from_code(2), HttpsError::Timeout);
    assert_eq!(
        HttpsError::from_plugin(PluginError::TimedOut),
        HttpsError::Timeout
    );
    assert_eq!(from_code(3), HttpsError::Tls);
    assert_eq!(from_code(7), HttpsError::PlatformStores);
    assert_eq!(from_code(4), HttpsError::Io);
    assert_eq!(from_code(5), HttpsError::TooLarge);
    assert_eq!(
        HttpsError::from_plugin(PluginError::TooLarge),
        HttpsError::TooLarge
    );
    assert_eq!(
        HttpsError::from_plugin(PluginError::Cancelled),
        HttpsError::Cancelled
    );
    assert_eq!(
        HttpsError::from_plugin(PluginError::HostGone),
        HttpsError::Closed
    );
    assert_eq!(
        HttpsError::from_plugin(PluginError::Missing),
        HttpsError::Unavailable
    );
    assert_eq!(
        HttpsError::from_plugin(PluginError::UnknownMethod),
        HttpsError::Mismatch
    );
    assert_eq!(
        HttpsError::from_plugin(PluginError::BadMessage),
        HttpsError::Mismatch
    );
    // Any other code, the bridge's -1 included.
    for code in [-1, 0, 8, i32::MIN, i32::MAX] {
        assert_eq!(from_code(code), HttpsError::Io, "code {code}");
    }
}

#[test]
fn https_errors_say_fixed_sentences() {
    let sentences: Vec<String> = every_variant().iter().map(ToString::to_string).collect();
    for (i, sentence) in sentences.iter().enumerate() {
        assert!(!sentence.is_empty());
        assert!(!sentences[..i].contains(sentence), "{sentence}");
    }
    for error in every_variant() {
        assert!(error.source().is_none(), "{error:?}");
    }
    // A fault or a platform half's message never shows.
    let refused = [RequestFault::Url, RequestFault::PlatformHalf];
    let refused = refused.map(|fault| HttpsError::Refused(fault).to_string());
    assert_eq!(refused[0], refused[1]);
    let from_message = HttpsError::from_plugin(PluginError::Plugin {
        code: 4,
        message: "https://api.example.com/secret".to_owned(),
    });
    assert!(!from_message.to_string().contains("secret"));
}

#[test]
fn the_error_codes_match_the_file() {
    let mut found = Vec::new();
    for line in VECTORS.lines() {
        let Some(rest) = line.strip_prefix("#   code ") else {
            continue;
        };
        let (number, rest) = rest.split_once(' ').expect("a number, then a name");
        let (name, _) = rest.split_once(':').expect("a name, then a colon");
        let code = match name {
            "connect" => CODE_CONNECT,
            "timeout" => CODE_TIMEOUT,
            "tls" => CODE_TLS,
            "io" => CODE_IO,
            "too large" => CODE_TOO_LARGE,
            "refused" => CODE_REFUSED,
            "platform stores" => CODE_PLATFORM_STORES,
            _ => panic!("an unknown code name: {name}"),
        };
        assert_eq!(number, code.to_string(), "{name}");
        found.push(code);
    }
    assert_eq!(found, [1, 2, 3, 4, 5, 6, 7]);
}
