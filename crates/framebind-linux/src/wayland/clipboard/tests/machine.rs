//! The transfers over real pipes and the clipboard's timer on `CLOCK_BOOTTIME`: Linux only, no
//! compositor (GitHub's Linux machine, the container). The bounds here are short and the clock
//! real: these tests check the kernel's side, which the scripted tests cannot.

use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::sync::mpsc::channel;

use framebind_core::image::Zeroizing;

use super::super::Payload;
use super::super::client::{FdEnd, set_nonblocking};
use super::super::reader::{PasteRefusal, read_paste, spawn_reader};
use super::super::writer::{MAX_CLIP_SEND_MS, Writers, write_clip};
use super::HANG_GUARD;
use crate::event_loop::{Descriptors, TimerSetting, boot_ms};

/// A pipe whose read end is non-blocking, as a paste's is.
fn pipe() -> (FdEnd, std::io::PipeWriter) {
    let (read_end, write_end) = std::io::pipe().expect("a pipe");
    let read_end = OwnedFd::from(read_end);
    set_nonblocking(&read_end).expect("non-blocking");
    (FdEnd(read_end), write_end)
}

#[test]
fn a_real_pipe_pastes_its_text() {
    let (read_end, mut write_end) = pipe();
    let (sender, receiver) = channel();
    spawn_reader(read_end, boot_ms, move |pasted| drop(sender.send(pasted))).expect("started");
    write_end.write_all("héllo".as_bytes()).expect("written");
    drop(write_end);
    let pasted = receiver.recv_timeout(HANG_GUARD).expect("delivered");
    assert_eq!(pasted.expect("read").as_slice(), "héllo".as_bytes());
}

#[test]
fn a_pipe_left_open_ends_at_the_bound() {
    let (mut read_end, _open) = pipe();
    let pasted = read_paste(&mut read_end, 50, boot_ms);
    assert_eq!(pasted.err(), Some(PasteRefusal::TimedOut));
}

#[test]
fn a_real_send_fills_a_pipe() {
    let data: Vec<u8> = (0..1_000_000u32).map(|i| (i % 251) as u8).collect();
    let (read_end, write_end) = std::io::pipe().expect("a pipe");
    let write_end = OwnedFd::from(write_end);
    set_nonblocking(&write_end).expect("non-blocking");
    let writers = Writers::default();
    let payload = Payload::Text(Arc::new(Zeroizing::new(data.clone())));
    assert!(writers.spawn(FdEnd(write_end), payload, boot_ms));
    let mut read = Vec::new();
    let mut read_end = read_end;
    read_end.read_to_end(&mut read).expect("read to the end");
    assert_eq!(read, data);
}

#[test]
fn a_send_to_a_closed_pipe_ends_quietly() {
    let (read_end, write_end) = std::io::pipe().expect("a pipe");
    drop(read_end);
    let write_end = OwnedFd::from(write_end);
    set_nonblocking(&write_end).expect("non-blocking");
    // `EPIPE`, not a signal: Rust's runtime ignores `SIGPIPE`.
    assert!(!write_clip(
        &mut FdEnd(write_end),
        b"clip",
        MAX_CLIP_SEND_MS,
        boot_ms
    ));
}

#[test]
fn the_clipboard_timer_fires() {
    let descriptors = Descriptors::new(false).expect("descriptors");
    let (display, _open) = std::io::pipe().expect("a stand-in display");
    descriptors
        .set_clip_timer(TimerSetting::after_ns(1_000_000))
        .expect("set");
    let ready = descriptors
        .wait(std::os::fd::AsFd::as_fd(&display), false)
        .expect("a wait");
    assert!(ready.clip && !ready.timer && !ready.repeat);
    assert!(descriptors.drain_clip());
    descriptors
        .set_clip_timer(TimerSetting::Cancel)
        .expect("cancel");
    assert!(!descriptors.drain_clip());
}

/// `CLOCK_BOOTTIME`'s number in the kernel's `fdinfo`.
const BOOTTIME_CLOCK_ID: &str = "clockid: 7";

#[test]
fn the_clipboard_timer_counts_a_suspend() {
    use std::os::fd::AsRawFd;
    let descriptors = Descriptors::new(false).expect("descriptors");
    let raw = descriptors.clip_timer().as_raw_fd();
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{raw}")).expect("fdinfo");
    assert!(
        info.lines().any(|line| line.trim() == BOOTTIME_CLOCK_ID),
        "not on CLOCK_BOOTTIME: {info}"
    );
}
