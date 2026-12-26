//! The wanted present time of a frame (`HostCore::frame_at`).

use super::*;

const TIME_NS: u64 = 33_333_334;

/// A core with a surface, and the probe of its fake backend.
fn core_with_probe() -> (HostCore, Probe) {
    let (_lines, log) = recording_log();
    let mut core = HostCore::new(FontCollection::single(font()), Arc::new(log), gallery());
    assert!(core.config(DENSITY, 1.0, 0, false, |_, _| {}));
    let (fake, probe) = FakeBackend::new();
    core.attach(Box::new(fake), SIZE);
    (core, probe)
}

#[test]
fn frame_at_hands_its_time_to_the_backend() {
    let (mut core, probe) = core_with_probe();
    core.frame_at(FRAME_NS, &mut NoAccessibility, Some(TIME_NS));
    let drawn = probe.drawn.recv_timeout(WAIT).expect("frame drawn");
    assert_eq!(drawn.desired_present_ns, Some(TIME_NS));
}

#[test]
fn frame_sends_no_time() {
    let (mut core, probe) = core_with_probe();
    core.frame(FRAME_NS, &mut NoAccessibility);
    let drawn = probe.drawn.recv_timeout(WAIT).expect("frame drawn");
    assert_eq!(drawn.desired_present_ns, None);
}

#[test]
fn a_frame_at_in_the_background_draws_nothing() {
    let (mut core, _probe) = core_with_probe();
    core.foreground(false, &mut NoAccessibility);
    let submitted = core.submitted_frames();
    assert!(!core.frame_at(2 * FRAME_NS, &mut NoAccessibility, Some(TIME_NS)));
    assert_eq!(
        core.submitted_frames(),
        submitted,
        "nothing is handed over in the background, whatever the time"
    );
}
