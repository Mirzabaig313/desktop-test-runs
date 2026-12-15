//! The surface call: it runs on the render thread, after the packet handed over before it, at
//! most once for each time it is handed over, and never once the thread draws no more.

use super::*;
use crate::testing::{Call, Probe};

use std::sync::mpsc::{Receiver, channel};

/// A call that sends `name`, the thread it runs on and how many backend calls came before it.
fn recording(
    name: &'static str,
    calls: &Arc<Mutex<Vec<Call>>>,
) -> (SurfaceCall, Receiver<(&'static str, String, usize)>) {
    let (ran, seen) = channel();
    let calls = Arc::clone(calls);
    let call: SurfaceCall = Arc::new(move || {
        let thread = std::thread::current().name().unwrap_or("").to_owned();
        let before = calls.lock().expect("calls lock").len();
        let _ = ran.send((name, thread, before));
    });
    (call, seen)
}

/// A render thread over a fake held in its first draw, of packet 1.
fn held(fake: FakeBackend, probe: &Probe) -> RenderThread {
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake.gated()), Box::new(log));
    rt.submit(packet(1));
    probe.entered.recv_timeout(WAIT).expect("draw 1 started");
    rt
}

#[test]
fn a_surface_call_runs_after_the_packet_before_it() {
    let (fake, probe) = FakeBackend::new();
    let rt = held(fake, &probe);
    let (call, seen) = recording("call", &probe.calls);
    rt.submit(packet(2));
    // Handed over while draw 1 runs: this returns at once, and the call waits for draw 2.
    rt.surface_call(call);
    assert!(seen.try_recv().is_err(), "the caller's thread runs nothing");
    probe.go.send(()).expect("release draw 1");
    let ran = seen.recv_timeout(WAIT).expect("the call ran");
    assert_eq!(ran, ("call", RENDER_THREAD_NAME.to_owned(), 2));
    rt.stop();
    assert!(seen.try_recv().is_err(), "once");
}

#[test]
fn a_surface_call_alone_draws_nothing() {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    let (call, seen) = recording("call", &probe.calls);
    rt.surface_call(Arc::clone(&call));
    seen.recv_timeout(WAIT).expect("the call ran");
    rt.surface_call(call);
    seen.recv_timeout(WAIT).expect("handed over again, it ran");
    rt.stop();
    assert!(probe.calls.lock().expect("calls lock").is_empty());
}

#[test]
fn a_second_surface_call_replaces_the_waiting_one() {
    let (fake, probe) = FakeBackend::new();
    let rt = held(fake, &probe);
    let (first, first_seen) = recording("first", &probe.calls);
    let (second, second_seen) = recording("second", &probe.calls);
    rt.surface_call(first);
    rt.surface_call(second);
    probe.go.send(()).expect("release draw 1");
    second_seen.recv_timeout(WAIT).expect("the newer call ran");
    rt.stop();
    assert!(first_seen.try_recv().is_err(), "the older one did not");
}

#[test]
fn a_failed_backend_runs_no_surface_call() {
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Ok(()), Err(RenderError::SurfaceLost)];
    let rt = held(fake, &probe);
    let (call, seen) = recording("call", &probe.calls);
    rt.submit(packet(2));
    rt.surface_call(Arc::clone(&call));
    probe.go.send(()).expect("release draw 1");
    probe
        .dropped
        .recv_timeout(WAIT)
        .expect("backend dropped after draw 2 failed");
    rt.surface_call(call);
    rt.stop();
    assert!(seen.try_recv().is_err(), "the surface is lost");
}
