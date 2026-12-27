use std::collections::VecDeque;

use super::*;
use crate::backend::{Atlas, WARN_ACQUIRE_TIMEOUT};
use crate::d3d::device_error;
use crate::d3d::tests::DEVICE_REMOVED;
use crate::geometry::Size;

/// The largest side the loop's upload checks take, as a device at feature level 11_0 has.
const MAX_SIDE: u32 = 16_384;

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Wait,
    /// The ring half and each upload's `Debug` text (kind and size, never the bytes).
    Encode {
        half: usize,
        uploads: Vec<String>,
    },
    Warn(&'static str),
}
use Call::*;

/// A device as scripted results; records every call. A script that runs out answers "ready" and
/// "presented".
#[derive(Default)]
struct FakeOps {
    calls: Vec<Call>,
    waits: VecDeque<Result<bool, RenderError>>,
    /// The ring half each wait was for.
    waited_for: Vec<usize>,
    encodes: VecDeque<Result<(), RenderError>>,
}

impl D3dOps for FakeOps {
    fn wait_frame(&mut self, half: usize) -> Result<bool, RenderError> {
        self.waited_for.push(half);
        self.calls.push(Wait);
        self.waits.pop_front().unwrap_or(Ok(true))
    }

    fn encode_and_present(
        &mut self,
        half: usize,
        uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError> {
        let uploads = uploads.iter().map(|u| format!("{u:?}")).collect();
        self.calls.push(Encode { half, uploads });
        self.encodes.pop_front().unwrap_or(Ok(()))?;
        Ok(FrameStats {
            record_and_submit_us: 7,
            ..FrameStats::default()
        })
    }

    fn warn(&mut self, kind: &'static str) {
        self.calls.push(Warn(kind));
    }
}

fn sized() -> D3dLoop {
    let mut flow = D3dLoop::new(MAX_SIDE);
    flow.set_size(Size { w: 64, h: 32 });
    flow
}

fn grey_resize() -> Vec<TextureUpload> {
    vec![TextureUpload::resize(Atlas::Grey, 256)]
}

#[test]
fn presented_frames_take_the_ring_halves_in_turn() {
    let mut flow = sized();
    let mut ops = FakeOps::default();
    for _ in 0..3 {
        let stats = flow.draw(&mut ops, Vec::new()).expect("drawn");
        assert_eq!(stats.record_and_submit_us, 7);
    }
    let halves: Vec<usize> = ops
        .calls
        .iter()
        .filter_map(|call| match call {
            Encode { half, .. } => Some(*half),
            _ => None,
        })
        .collect();
    assert_eq!(halves, [0, 1, 0]);
    assert_eq!(
        ops.waited_for, halves,
        "each half is free before it is packed"
    );
    assert_eq!(flow.presented(), 3);
}

#[test]
fn a_late_wait_skips_and_keeps_the_uploads() {
    let mut flow = sized();
    let mut ops = FakeOps::default();
    ops.waits.push_back(Ok(false));
    let stats = flow
        .draw(&mut ops, grey_resize())
        .expect("skipped, not failed");
    assert_eq!(stats, FrameStats::default());
    assert_eq!(ops.calls, [Wait, Warn(WARN_ACQUIRE_TIMEOUT)]);
    assert!(flow.stale(), "the screen does not show the skipped frame");
    assert_eq!(flow.presented(), 0);

    flow.draw(&mut ops, Vec::new()).expect("drawn");
    assert_eq!(
        ops.calls[2..],
        [
            Wait,
            Encode {
                half: 0,
                uploads: vec!["Resize(256)".to_owned()]
            }
        ]
    );
    assert!(!flow.stale());
    assert!(
        flow.pending_mut().is_empty(),
        "the uploads went with the frame"
    );
}

#[test]
fn a_removed_device_fails_every_later_draw() {
    let mut flow = sized();
    let mut ops = FakeOps::default();
    ops.encodes.push_back(Err(device_error(DEVICE_REMOVED)));
    let failed = flow.draw(&mut ops, Vec::new());
    assert!(matches!(failed, Err(RenderError::Device(code)) if code == DEVICE_REMOVED));
    let calls = ops.calls.len();

    let again = flow.draw(&mut ops, grey_resize());
    assert!(matches!(again, Err(RenderError::Device(code)) if code == DEVICE_REMOVED));
    let redrawn = flow.redraw(&mut ops, true);
    assert!(matches!(redrawn, Err(RenderError::Device(code)) if code == DEVICE_REMOVED));
    assert_eq!(ops.calls.len(), calls, "a poisoned loop calls nothing");
}

#[test]
fn a_failed_wait_poisons_the_loop() {
    let mut flow = sized();
    let mut ops = FakeOps::default();
    ops.waits.push_back(Err(RenderError::Device(-5)));
    assert!(matches!(
        flow.draw(&mut ops, Vec::new()),
        Err(RenderError::Device(-5))
    ));
    assert!(matches!(
        flow.draw(&mut ops, Vec::new()),
        Err(RenderError::Device(-5))
    ));
    assert_eq!(ops.calls, [Wait]);
}

#[test]
fn a_size_without_area_draws_nothing() {
    let mut flow = D3dLoop::new(MAX_SIDE);
    flow.set_size(Size { w: 0, h: 40 });
    let mut ops = FakeOps::default();
    let stats = flow.draw(&mut ops, grey_resize()).expect("nothing to draw");
    assert_eq!(stats, FrameStats::default());
    assert!(ops.calls.is_empty());
    assert!(!flow.stale(), "nothing is shown to be stale");
    assert_eq!(flow.purge_image_count(), 0);
    assert!(
        !flow.pending_mut().is_empty(),
        "the uploads wait for a size"
    );
}

#[test]
fn a_redraw_draws_only_a_stale_frame_with_a_scene() {
    let mut flow = sized();
    let mut ops = FakeOps::default();
    flow.draw(&mut ops, Vec::new()).expect("drawn");
    flow.redraw(&mut ops, true).expect("nothing stale");
    assert_eq!(ops.calls.len(), 2, "a frame on screen is not drawn again");

    ops.waits.push_back(Ok(false));
    flow.draw(&mut ops, Vec::new()).expect("skipped");
    flow.redraw(&mut ops, false).expect("no scene kept");
    assert_eq!(ops.calls.len(), 4);
    flow.redraw(&mut ops, true).expect("redrawn");
    assert_eq!(
        ops.calls[4..],
        [
            Wait,
            Encode {
                half: 1,
                uploads: Vec::new()
            }
        ]
    );
    assert!(flow.presented_since(1));
}

#[test]
fn a_purge_counts_both_buffers() {
    assert_eq!(sized().purge_image_count(), BUFFER_COUNT);
    assert_eq!(BUFFER_COUNT, 2);
}
