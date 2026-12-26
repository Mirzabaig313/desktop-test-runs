//! A pick over the fake picker: what each end answers, and what a cancel and the close do before,
//! during and after it.

use std::sync::mpsc::{self, Receiver};

use framebind_core::plugin::PluginError;
use framebind_plugin_file_picker::MAX_FILE_NAME_BYTES;
use framebind_plugin_file_picker::platform::{ErrorCode, PICK};
use framebind_test::plugin::half::HalfDriver;

use super::fake::{Asked, DropTell, FakeFile, FakeScreen};
use super::{LONG, Reply, coded, file_of, request};

/// What the picker was asked next.
fn next(asked: &Receiver<Asked>) -> Asked {
    asked
        .recv_timeout(LONG)
        .expect("the half asks something of the picker")
}

fn present(types: &[&str]) -> Asked {
    Asked::Present(types.iter().map(|text| (*text).to_owned()).collect())
}

#[test]
fn a_picked_file_is_the_answer() {
    let (screen, asked) = FakeScreen::new();
    let driver = HalfDriver::new(screen.half());
    let ticket = driver.call(PICK, request(&["text/plain", "image/*"]));
    assert_eq!(next(&asked), present(&["text/plain", "image/*"]));
    screen.answer(0).picked(Box::new(FakeFile::named("a.txt")));
    let reply = ticket.answer().expect("the file is read");
    let expected = Reply {
        name: "a.txt".to_owned(),
        mime_type: "text/plain".to_owned(),
        bytes: b"abc".to_vec(),
    };
    assert_eq!(file_of(&reply), Some(expected));
}

#[test]
fn a_reply_holds_the_name_and_type_rules() {
    // Two bytes a letter after the first byte, so the cap falls inside a letter.
    let long = format!("a{}", "é".repeat(600));
    let cases = [
        (long.as_str(), Some("Image/PNG"), "image/png"),
        ("", None, "application/octet-stream"),
        ("b", Some("text/*"), "application/octet-stream"),
        ("c", Some("text/plain; x=1"), "application/octet-stream"),
    ];
    let (screen, asked) = FakeScreen::new();
    let driver = HalfDriver::new(screen.half());
    for (index, (name, mime_type, sent_type)) in cases.into_iter().enumerate() {
        let ticket = driver.call(PICK, request(&[]));
        assert_eq!(next(&asked), present(&[]));
        screen.answer(index).picked(Box::new(FakeFile {
            mime_type: mime_type.map(str::to_owned),
            ..FakeFile::named(name)
        }));
        let reply = ticket.answer().expect("the file is read");
        let reply = file_of(&reply).expect("a file");
        assert_eq!(reply.mime_type, sent_type);
        assert!(name.starts_with(&reply.name));
        assert_eq!(reply.name.len(), name.len().min(MAX_FILE_NAME_BYTES - 1));
    }
}

#[test]
fn a_closed_picker_answers_no_file() {
    let (screen, asked) = FakeScreen::new();
    let driver = HalfDriver::new(screen.half());
    let ticket = driver.call(PICK, request(&[]));
    next(&asked);
    // The system may tell of one swipe twice.
    let answer = screen.answer(0);
    answer.closed();
    answer.closed();
    assert_eq!(file_of(&ticket.answer().expect("a reply")), None);
}

#[test]
fn a_picker_that_never_showed_is_unreadable() {
    let (screen, asked) = FakeScreen::new();
    let driver = HalfDriver::new(screen.half());
    let ticket = driver.call(PICK, request(&[]));
    next(&asked);
    screen.answer(0).failed();
    assert_eq!(ticket.answer(), coded(ErrorCode::Unreadable));
    // A picker that went away with no word ends its pick too.
    let ticket = driver.call(PICK, request(&[]));
    next(&asked);
    screen.drop_answers();
    assert_eq!(ticket.answer(), coded(ErrorCode::Unreadable));
}

#[test]
fn a_cancel_closes_the_picker_once() {
    let (screen, asked) = FakeScreen::new();
    let driver = HalfDriver::new(screen.half());
    let ticket = driver.call(PICK, request(&[]));
    next(&asked);
    driver.cancel(&ticket);
    // The picker has not ended: neither the hook nor the pick's thread waits for it.
    driver.wait_for_hooks();
    driver.wait_for_calls();
    assert_eq!(next(&asked), Asked::Dismiss(0, false));
    let ticket = driver.call(PICK, request(&[]));
    assert_eq!(next(&asked), present(&[]), "the place is free again");
    // The first picker's own end comes late and reaches nobody.
    let (dropped_to, dropped) = mpsc::channel();
    screen.answer(0).picked(Box::new(FakeFile {
        dropped: Some(DropTell(dropped_to)),
        ..FakeFile::named("late")
    }));
    assert_eq!(dropped.try_recv(), Ok(()));
    screen.answer(1).closed();
    assert_eq!(file_of(&ticket.answer().expect("a reply")), None);
    assert_eq!(asked.try_recv().ok(), None);
}

#[test]
fn the_close_closes_the_picker() {
    let (screen, asked) = FakeScreen::new();
    let driver = HalfDriver::new(screen.half());
    let ticket = driver.call(PICK, request(&[]));
    next(&asked);
    driver.close();
    driver.wait_for_hooks();
    driver.wait_for_calls();
    assert_eq!(next(&asked), Asked::Dismiss(0, false));
    assert_eq!(ticket.answer(), Err(PluginError::HostGone));
}

#[test]
fn a_cancel_while_presenting_still_closes() {
    let (screen, asked) = FakeScreen::new();
    let driver = HalfDriver::new(screen.half());
    let (runs, go) = screen.hold_present();
    let ticket = driver.call(PICK, request(&[]));
    runs.recv_timeout(LONG).expect("the pick is being shown");
    driver.cancel(&ticket);
    driver.wait_for_hooks();
    go.send(()).expect("the picker waits");
    driver.wait_for_calls();
    assert_eq!(next(&asked), present(&[]));
    assert_eq!(next(&asked), Asked::Dismiss(0, false));
}

#[test]
fn a_cancel_after_the_pick_changes_nothing() {
    let (screen, asked) = FakeScreen::new();
    let driver = HalfDriver::new(screen.half());
    let ticket = driver.call(PICK, request(&[]));
    next(&asked);
    screen.answer(0).picked(Box::new(FakeFile::named("a")));
    driver.wait_for_calls();
    driver.cancel(&ticket);
    driver.wait_for_hooks();
    assert!(ticket.answer().is_ok());
    assert_eq!(asked.try_recv().ok(), None, "no picker is closed");
}

#[test]
fn a_second_pick_is_busy() {
    let (screen, asked) = FakeScreen::new();
    let driver = HalfDriver::new(screen.half());
    let first = driver.call(PICK, request(&[]));
    next(&asked);
    let second = driver.call(PICK, request(&[]));
    assert_eq!(second.answer(), coded(ErrorCode::Busy));
    screen.answer(0).closed();
    assert!(first.answer().is_ok());
}
