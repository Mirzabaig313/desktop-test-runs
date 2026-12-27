//! What a passed deadline does to the backend's waits, and how soon it finds a frame the system refused.

use std::time::Instant;

use super::super::flow::{BufferState, NOT_PERMITTED};
use super::super::owed;
use super::layer::backend_over;
use super::{CLEAR, atlas_uploads, every_kind_scene, surface, with_told_state};
use crate::backend::{
    Backend, FAILED_FRAME_FOUND_BY, FramePacket, RenderBackend, RenderError, WARN_ACQUIRE_TIMEOUT,
};
use crate::renderer_config::RendererConfig;

fn frame() -> FramePacket {
    FramePacket::new(every_kind_scene(), atlas_uploads(), CLEAR)
}

/// A frame that was committed and that the system then refused counts as presented all the same, and is
/// found out by the draw the constant names.
#[test]
fn a_refused_frame_is_found_by_the_third() {
    let size = surface(64);
    let Some((_layer, mut backend)) = backend_over(size, size, &RendererConfig::new()) else {
        return;
    };
    for _ in 1..FAILED_FRAME_FOUND_BY {
        backend.draw(frame()).expect("committed");
    }
    let committed = u64::from(FAILED_FRAME_FOUND_BY) - 1;
    assert_eq!(backend.presented_frames(), committed, "none is known bad");
    let refused = BufferState::Failed(NOT_PERMITTED);
    let found = with_told_state(refused, || backend.draw(frame()));
    assert!(matches!(found, Err(RenderError::SurfaceLost)));
    assert_eq!(backend.presented_frames(), committed);
}

/// Past its deadline the backend asks for no drawable, commits no clear, and leaves what it holds to
/// the next one, in no time.
#[test]
fn a_backend_past_its_deadline_waits_for_nothing() {
    let size = surface(64);
    let Some((_layer, mut backend)) = backend_over(size, size, &RendererConfig::new()) else {
        return;
    };
    backend.draw(frame()).expect("drawn in time");
    backend.core().wait_all_slots().expect("done");
    let deadline = backend.deadline().expect("Metal has a deadline");
    deadline.end_by(Instant::now());
    backend.draw(frame()).expect("skipped");
    assert_eq!(backend.presented_frames(), 1);
    let kinds: Vec<_> = backend.take_warnings().iter().map(|w| w.kind).collect();
    assert_eq!(kinds, [WARN_ACQUIRE_TIMEOUT]);
    assert_eq!(owed::waiting().0, 0);
    let started = Instant::now();
    with_told_state(BufferState::Pending, || drop(backend));
    assert!(started.elapsed().as_millis() < 500, "no wait of a second");
    assert!(owed::waiting().0 > 0, "kept for the next renderer");
}
