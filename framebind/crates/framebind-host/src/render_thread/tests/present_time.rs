//! The wanted present time travels with its packet to the backend (`Backend::draw_at`).

use super::*;

const TIME_A_NS: u64 = 16_666_667;
const TIME_B_NS: u64 = 33_333_334;

#[test]
fn a_submitted_time_reaches_draw_at() {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit_at(packet(1), Some(TIME_A_NS));
    let drawn = probe.drawn.recv_timeout(WAIT).expect("draw 1");
    assert_eq!(drawn.desired_present_ns, Some(TIME_A_NS));
    rt.stop();
}

#[test]
fn a_frame_without_a_time_sends_none() {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    // One at a time: a packet that waits is replaced by the next, and the test needs both drawn.
    rt.submit(packet(1));
    let plain = probe.drawn.recv_timeout(WAIT).expect("draw 1");
    rt.submit_at(packet(2), None);
    let none = probe.drawn.recv_timeout(WAIT).expect("draw 2");
    assert_eq!(plain.desired_present_ns, None, "submit sends no time");
    assert_eq!(none.desired_present_ns, None);
    rt.stop();
}

#[test]
fn a_replacing_packet_brings_its_own_time() {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake.gated()), Box::new(log));
    rt.submit(packet(1));
    probe.entered.recv_timeout(WAIT).expect("draw 1 started");
    // Packet 2 waits with a time and packet 3 replaces it with none; packet 4 replaces that with
    // another time. The draw sees the last packet's time, not an earlier one's.
    rt.submit_at(packet(2), Some(TIME_A_NS));
    rt.submit_at(packet(3), None);
    rt.submit_at(packet(4), Some(TIME_B_NS));
    probe.go.send(()).expect("release draw 1");
    let first = probe.drawn.recv_timeout(WAIT).expect("draw 1");
    let last = probe.drawn.recv_timeout(WAIT).expect("draw 4");
    assert_eq!(first.desired_present_ns, None);
    assert_eq!(last.clear, Rgba(4, 0, 0, 255));
    assert_eq!(last.desired_present_ns, Some(TIME_B_NS));
    rt.stop();
}

#[test]
fn a_replaced_packets_time_does_not_stay() {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake.gated()), Box::new(log));
    rt.submit(packet(1));
    probe.entered.recv_timeout(WAIT).expect("draw 1 started");
    rt.submit_at(packet(2), Some(TIME_A_NS));
    rt.submit_at(packet(3), None);
    probe.go.send(()).expect("release draw 1");
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    let last = probe.drawn.recv_timeout(WAIT).expect("draw 3");
    assert_eq!(last.clear, Rgba(3, 0, 0, 255));
    assert_eq!(
        last.desired_present_ns, None,
        "the replaced packet's time is not the new packet's"
    );
    rt.stop();
}

/// Rule 11: a time with each packet adds no heap operation on either thread.
#[test]
fn steady_frames_with_times_stay_off_the_heap() {
    let _serial = heap::exclusive();
    let finished = Finished::default();
    let mut backend = Recycler::new(&finished);
    backend.track = true;
    let rt = RenderThread::spawn(Box::new(backend), Box::new(|_: &str| {}));
    heap::mark(heap::Role::Ui);
    // Warm up: the second frame makes the first scene a spare.
    for n in 1..=2 {
        rt.submit_at(list_packet(new_list()), Some(TIME_A_NS * u64::from(n)));
        wait_finished(&finished, n);
    }
    let counts = heap::measure(|| {
        for n in 3..13 {
            let mut scene = rt.take_spare_scene().expect("a spare after every frame");
            fill(&mut scene);
            rt.submit_at(list_packet(scene), Some(TIME_A_NS * u64::from(n)));
            wait_finished(&finished, n);
        }
    });
    assert_eq!(counts, (0, 0), "(UI, render) heap operations");
    rt.stop();
}
