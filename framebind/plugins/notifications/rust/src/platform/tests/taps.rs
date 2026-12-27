//! The way of a tap to the app.

use framebind_core::plugin::HalfEvents;

use super::*;
use crate::platform::TAPPED;

fn sink(desk: &Desk) -> TapSink {
    desk.system.lock().taps.clone().expect("the engine's sink")
}

fn event(id: u32, place: u32) -> (u32, Vec<u8>) {
    let mut payload = vec![1];
    payload.extend(id.to_le_bytes());
    payload.extend(place.to_le_bytes());
    (TAPPED, payload)
}

/// An app's end that keeps each event, and can hold the first one.
fn listener(gate: Option<Gate>) -> (HalfEvents, Receiver<(u32, Vec<u8>)>) {
    let (event_to, events) = mpsc::channel();
    let gate = Mutex::new(gate);
    let emit = move |event, payload| {
        let gate = gate.lock().unwrap_or_else(PoisonError::into_inner).take();
        pass(gate);
        let _ = event_to.send((event, payload));
    };
    (HalfEvents::new(Arc::new(emit)), events)
}

#[test]
fn a_tap_reaches_the_app() {
    let desk = Desk::new();
    let (events, told) = listener(None);
    desk.engine.listen(events);
    sink(&desk).tell(23, i64::from(u32::MAX));
    assert_eq!(told.try_recv(), Ok(event(23, u32::MAX)));
}

#[test]
fn the_newest_of_two_taps_waits() {
    let desk = Desk::new();
    let taps = sink(&desk);
    taps.tell(1, 10);
    taps.tell(2, 20);
    let (events, told) = listener(None);
    desk.engine.listen(events);
    assert_eq!(told.try_iter().collect::<Vec<_>>(), [event(2, 20)]);
}

#[test]
fn a_false_tap_tells_nothing() {
    let desk = Desk::new();
    let (events, told) = listener(None);
    desk.engine.listen(events);
    let taps = sink(&desk);
    for (id, place) in [
        (24, 0),
        (-1, 0),
        (i64::MAX, 0),
        (i64::MIN, 0),
        (1 << 32, 0),
        (0, -1),
        (0, 1 << 32),
        (0, i64::MIN),
    ] {
        taps.tell(id, place);
    }
    assert!(told.try_recv().is_err());
    // Nor does one take the place of a tap that waits.
    desk.engine.unlisten();
    taps.tell(3, 4);
    taps.tell(24, 4);
    let (events, told) = listener(None);
    desk.engine.listen(events);
    assert_eq!(told.try_recv(), Ok(event(3, 4)));
}

#[test]
fn taps_during_a_slow_one_leave_the_newest() {
    let desk = Desk::new();
    let (gate, held) = gate();
    let (events, told) = listener(Some(gate));
    desk.engine.listen(events);
    let taps = sink(&desk);
    let first = taps.clone();
    let sender = std::thread::spawn(move || first.tell(0, 0));
    held.wait_until_it_runs();
    for id in 1..=5 {
        // Each returns at once.
        taps.tell(id, 0);
    }
    held.let_go();
    sender.join().expect("the first tap");
    let told: Vec<_> = told.try_iter().collect();
    assert_eq!(told, [event(0, 0), event(5, 0)]);
}

#[test]
fn a_panic_in_the_hosts_end_stops_no_tap() {
    let desk = Desk::new();
    let taps = sink(&desk);
    let broken = HalfEvents::new(Arc::new(|_, _| panic!("the host panics")));
    desk.engine.listen(broken);
    let first = taps.clone();
    assert!(std::thread::spawn(move || first.tell(1, 0)).join().is_err());
    let (events, told) = listener(None);
    desk.engine.unlisten();
    desk.engine.listen(events);
    taps.tell(2, 0);
    assert_eq!(told.try_iter().last(), Some(event(2, 0)));
}

#[test]
fn a_tap_after_the_app_stopped_listening_waits() {
    let desk = Desk::new();
    let (events, told) = listener(None);
    desk.engine.listen(events);
    desk.engine.unlisten();
    sink(&desk).tell(1, 0);
    assert!(told.try_recv().is_err());
    let (events, told) = listener(None);
    desk.engine.listen(events);
    assert_eq!(told.try_recv(), Ok(event(1, 0)));
}

#[test]
fn a_tap_after_the_close_tells_nothing() {
    let desk = Desk::new();
    let taps = sink(&desk);
    let (events, told) = listener(None);
    desk.engine.listen(events);
    desk.engine.close();
    taps.tell(1, 0);
    assert!(told.try_recv().is_err());
    let printed = format!("{taps:?}");
    assert_eq!(
        printed,
        "TapSink { has_waiting: false, is_listening: false, .. }"
    );
}

#[test]
fn the_surface_runs_its_taps_while_the_app_listens() {
    let desk = Desk::new();
    let events = desk.driver.listen();
    desk.driver.unlisten();
    desk.driver.listen();
    desk.close();
    let asked = [
        Asked::StartTaps,
        Asked::StopTaps,
        Asked::StartTaps,
        Asked::Close,
        Asked::StopTaps,
    ];
    assert_eq!(desk.system.take_asked(), asked);
    drop(events);
}

#[test]
fn a_listen_after_the_close_starts_nothing() {
    let desk = Desk::new();
    desk.engine.close();
    let (events, told) = listener(None);
    desk.engine.listen(events);
    sink(&desk).tell(1, 0);
    assert!(told.try_recv().is_err());
    assert_eq!(desk.system.take_asked(), [Asked::Close]);
}

#[test]
fn a_drop_with_no_close_stops_the_taps() {
    let system = System::new();
    let surface = Arc::clone(&system);
    let engine = NoticeEngine::new(|_| surface);
    drop(engine);
    assert_eq!(system.take_asked(), [Asked::Close], "none were started");
    let surface = Arc::clone(&system);
    let engine = NoticeEngine::new(|_| surface);
    engine.listen(listener(None).0);
    drop(engine);
    let ends = [Asked::StartTaps, Asked::Close, Asked::StopTaps];
    assert_eq!(system.take_asked(), ends);
}
