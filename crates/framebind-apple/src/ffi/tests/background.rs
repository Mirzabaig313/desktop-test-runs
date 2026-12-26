//! The move to the background on an iPhone: the shell's call returns once the render thread has run the
//! purge, since the system refuses the app's GPU work after it.

use framebind_host::testing::Call;

use super::*;

/// A host that logs to `recorder`, drawing into `fake`.
fn host_into(fake: FakeBackend) -> i64 {
    let host = new_host();
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    host
}

fn purges(probe: &Probe) -> usize {
    let calls = probe.calls.lock().expect("calls lock");
    calls
        .iter()
        .filter(|call| matches!(call, Call::Purge { .. }))
        .count()
}

#[test]
fn the_background_returns_after_its_purge() {
    take_lines();
    let (fake, probe) = FakeBackend::new();
    let host = host_into(fake);
    framebind_host_frame(host, FRAME_NS);
    host_of(host)
        .expect("a live host")
        .foreground_waiting(false, Some(WAIT));
    assert_eq!(purges(&probe), 1, "run, not only sent");
    assert!(!lines_of(LOG_INFO).contains(&"background_purge=late".to_owned()));
    framebind_host_destroy(host);
}

#[test]
fn a_late_background_purge_is_not_waited_out() {
    take_lines();
    let (fake, probe) = FakeBackend::new();
    let host = host_into(fake.gated());
    framebind_host_frame(host, FRAME_NS);
    probe.entered.recv_timeout(WAIT).expect("the draw started");
    // The render thread is held in its draw, so the purge cannot run.
    host_of(host)
        .expect("a live host")
        .foreground_waiting(false, Some(std::time::Duration::ZERO));
    assert_eq!(purges(&probe), 0);
    assert!(lines_of(LOG_INFO).contains(&"background_purge=late".to_owned()));
    probe.go.send(()).expect("release the draw");
    framebind_host_destroy(host);
}
