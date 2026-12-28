//! The wire's vectors, `plugins/live-update/wire-vectors.txt`, through the whole half.

use std::sync::Arc;

use framebind_core::plugin::PluginError;
use framebind_notice_center::testing::FakeCenter;
use framebind_plugin_live_update::platform::{
    ACCESS, END, END_ALL, OPEN_PROMOTION_SETTINGS, REQUEST_NOTIFICATIONS, SET_CHANNEL_NAME, SHOW,
};

use super::{driver, show_reply};

const VECTORS: &str = include_str!("../../../wire-vectors.txt");

/// The method a request line names; `None` for a reply line.
fn method_of(name: &str) -> Option<u32> {
    match name {
        "access" => Some(ACCESS),
        "request-notifications" => Some(REQUEST_NOTIFICATIONS),
        "open-promotion-settings" => Some(OPEN_PROMOTION_SETTINGS),
        "set-channel-name" => Some(SET_CHANNEL_NAME),
        "show" => Some(SHOW),
        "end" => Some(END),
        "end-all" => Some(END_ALL),
        _ => None,
    }
}

fn bytes_of(hex: &str) -> Vec<u8> {
    let digits = if hex == "-" { "" } else { hex };
    let pairs = digits.as_bytes().chunks(2);
    pairs
        .map(|pair| {
            let pair = std::str::from_utf8(pair).expect("ASCII digits");
            u8::from_str_radix(pair, 16).expect("two hex digits")
        })
        .collect()
}

/// The request lines of a section, each in its three parts.
fn requests(section: &str) -> Vec<(u32, &str, &str)> {
    let lines = section.lines().filter(|line| !line.starts_with('#'));
    lines
        .filter_map(|line| {
            let mut parts = line.split(" => ");
            let method = method_of(parts.next()?)?;
            Some((method, parts.next()?, parts.next()?))
        })
        .collect()
}

#[test]
fn every_valid_request_is_answered() {
    let (valid, _) = VECTORS.split_once("\n# invalid\n").expect("two sections");
    let center = Arc::new(FakeCenter::new());
    let driver = driver(&center, None);
    let mut shows = 0;
    for (method, fields, hex) in requests(valid) {
        let payload = bytes_of(hex);
        if method != SHOW {
            assert!(driver.call(method, payload).answer().is_ok(), "{fields}");
            continue;
        }
        assert_eq!(show_reply(&driver, payload), [0, 3], "{fields}");
        let posted = center.read(|state| state.posted.pop()).expect("a post");
        let title = fields.split(" | ").find_map(|f| f.strip_prefix("title="));
        assert_eq!(Some(posted.title.as_str()), title);
        shows += 1;
    }
    assert!(shows > 10, "the file holds shows");
}

#[test]
fn every_invalid_request_posts_nothing() {
    let (_, invalid) = VECTORS.split_once("\n# invalid\n").expect("two sections");
    let center = Arc::new(FakeCenter::new());
    let driver = driver(&center, None);
    let requests = requests(invalid);
    assert!(requests.len() > 10, "the file holds refused requests");
    for (method, hex, refusal) in requests {
        let answer = driver.call(method, bytes_of(hex)).answer();
        assert_eq!(answer, Err(PluginError::BadMessage), "{refusal}");
    }
    assert!(center.read(|state| state.posted.is_empty()));
}
