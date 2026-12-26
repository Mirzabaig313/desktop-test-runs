//! The half as a host sees it: its channel, its concurrency, its replies against the plugin's
//! vectors, and a half with no picker.

use std::sync::Arc;

use framebind_core::plugin::{PlatformHalf, PluginError};
use framebind_plugin_file_picker::CHANNEL;
use framebind_plugin_file_picker::platform::{ErrorCode, PICK};
use framebind_test::plugin::half::HalfDriver;
use framebind_test::wire_vectors::{hex_field, pairs, sections, text_field};

use super::fake::{Asked, FakeFile, FakeScreen};
use super::{LONG, coded, request};
use crate::half::FilePickerHalf;

const VECTORS: &str = include_str!("../../../wire-vectors.txt");

#[test]
fn the_channel_is_the_rust_halfs() {
    let half = FilePickerHalf::new();
    let channel = half.channel();
    assert_eq!(channel.name(), CHANNEL.name());
    assert!(channel.is_sensitive());
    assert_eq!(channel.message_limit(), CHANNEL.message_limit());
}

#[test]
fn every_reply_is_its_vector() {
    let (valid, _) = sections(VECTORS).expect("every vector line has three parts");
    let replies = valid.iter().filter(|vector| vector.name == "pick-reply");
    let (screen, asked) = FakeScreen::new();
    let driver = HalfDriver::new(screen.half());
    let mut read = 0;
    for (index, vector) in replies.enumerate() {
        let ticket = driver.call(PICK, request(&[]));
        assert!(matches!(asked.recv_timeout(LONG), Ok(Asked::Present(_))));
        match pairs(vector.fields).expect("pairs")[..] {
            [("result", "closed")] => screen.answer(index).closed(),
            [_, ("name", name), ("type", mime_type), ("data", data)] => {
                screen.answer(index).picked(Box::new(FakeFile {
                    name: text_field(name).expect("a name"),
                    mime_type: Some(text_field(mime_type).expect("a type")),
                    bytes: hex_field(data).expect("a vector's hex"),
                    dropped: None,
                }));
            }
            _ => panic!("{}", vector.line),
        }
        let expected = hex_field(vector.hex).expect("a vector's hex");
        // Not `assert_eq!`: one of them is 32 MiB.
        assert!(ticket.answer() == Ok(expected), "{}", vector.line);
        read += 1;
    }
    assert_eq!(read, 7, "every reply line is read");
}

#[test]
fn a_wrong_call_shows_nothing() {
    let (screen, asked) = FakeScreen::new();
    let half = screen.half();
    assert_eq!(half.concurrency(), 2, "a second pick is answered at once");
    let driver = HalfDriver::new(half);
    let answer = driver.call(PICK, vec![0]).answer();
    assert_eq!(answer, Err(PluginError::BadMessage));
    let answer = driver.call(PICK, request(&["not a type"])).answer();
    assert_eq!(answer, coded(ErrorCode::BadType));
    let answer = driver.call(PICK + 1, Vec::new()).answer();
    assert_eq!(answer, Err(PluginError::UnknownMethod));
    assert_eq!(asked.try_recv().ok(), None);
}

/// Checks that every call to `half` is answered `Missing`.
fn assert_unavailable(half: FilePickerHalf) {
    let driver = HalfDriver::new(Arc::new(half));
    for (method, payload) in [(PICK, request(&[])), (PICK, vec![0]), (PICK + 1, vec![])] {
        let answer = driver.call(method, payload).answer();
        assert_eq!(answer, Err(PluginError::Missing), "method {method}");
    }
    driver.close();
    driver.wait_for_hooks();
}

#[test]
fn a_half_with_no_picker_answers_missing() {
    assert_unavailable(FilePickerHalf::with_screen(None));
}

#[cfg(not(target_vendor = "apple"))]
#[test]
fn off_apple_every_call_is_missing() {
    assert_unavailable(FilePickerHalf::new());
}

#[test]
fn debug_hides_the_pick() {
    let (screen, asked) = FakeScreen::new();
    let half = screen.half();
    let driver = HalfDriver::new(Arc::clone(&half) as Arc<dyn PlatformHalf>);
    let ticket = driver.call(PICK, request(&["image/png"]));
    assert!(matches!(asked.recv_timeout(LONG), Ok(Asked::Present(_))));
    let shown = format!("{half:?}");
    assert!(shown.contains("picking: true"), "{shown}");
    assert!(!shown.contains("image"), "{shown}");
    let file = FakeFile::named("secret.txt");
    screen.answer(0).picked(Box::new(file));
    ticket.answer().expect("the file is read");
    assert!(!format!("{half:?}").contains("secret"));
}
