//! What the renderer does when a frame slot is late: a skipped frame, what a read finds after it,
//! and which slots the drop waits for. A late slot is made by hand, since a real GPU finishes a
//! tiny frame at once.

use objc2::rc::autoreleasepool;
use objc2_metal::MTLCommandQueue;

use super::super::{NO_UNREAD_FRAME, Renderer, Slot};
use super::{CLEAR, draw_image, metal_or_skip, surface, with_short_waits};
use crate::backend::RenderError;
use crate::backend::WARN_FENCE_TIMEOUT;
use crate::scene::Scene;

/// Makes slot `slot` look like a frame the GPU never finishes: a command buffer that is never
/// committed, with an event value nothing signals. A wait on it ends at the timeout.
pub(crate) fn stall_slot(renderer: &mut Renderer, slot: usize) {
    let command_buffer =
        autoreleasepool(|_| renderer.core.gpu.queue.commandBuffer()).expect("a command buffer");
    renderer.core.slots[slot] = Slot {
        value: renderer.core.next_value + 1_000_000,
        buffer: Some(command_buffer),
        glass: None,
    };
}

/// Puts slot `slot` back to a slot that never held a frame.
pub(crate) fn unstall_slot(renderer: &mut Renderer, slot: usize) {
    renderer.core.slots[slot] = Slot::default();
}

fn is_no_unread_frame(result: Result<crate::testing::reference::Image, RenderError>) -> bool {
    matches!(result, Err(RenderError::Unsupported(NO_UNREAD_FRAME)))
}

#[test]
fn reading_twice_is_refused() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(8))) else {
        return;
    };
    draw_image(&mut renderer, &Scene::default(), Vec::new(), CLEAR);
    assert!(is_no_unread_frame(renderer.read_image()));
    // A new frame is unread again.
    let image = draw_image(&mut renderer, &Scene::default(), Vec::new(), CLEAR);
    assert!(image.pixel(4, 4) == [30, 60, 90, 255], "the clear");
}

#[test]
fn reading_after_a_skipped_frame_is_refused() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(8))) else {
        return;
    };
    let scene = Scene::default();
    draw_image(&mut renderer, &scene, Vec::new(), CLEAR);
    stall_slot(&mut renderer, 1);
    with_short_waits(|| renderer.draw(&scene, Vec::new(), CLEAR)).expect("a late slot skips");
    assert_eq!(renderer.committed_frames(), 1);
    let kinds: Vec<_> = renderer.take_warnings().iter().map(|w| w.kind).collect();
    assert_eq!(kinds, [WARN_FENCE_TIMEOUT]);
    assert!(is_no_unread_frame(renderer.read_image()));
    // The slot frees up: the next frame draws and reads.
    unstall_slot(&mut renderer, 1);
    let image = draw_image(&mut renderer, &scene, Vec::new(), CLEAR);
    assert_eq!(renderer.committed_frames(), 2);
    assert!(image.pixel(4, 4) == [30, 60, 90, 255], "the clear");
}

#[test]
fn a_skipped_frame_leaves_the_unread_one_readable() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(8))) else {
        return;
    };
    let scene = Scene::default();
    renderer
        .draw(&scene, Vec::new(), CLEAR)
        .expect("the frame draws");
    stall_slot(&mut renderer, 1);
    with_short_waits(|| renderer.draw(&scene, Vec::new(), CLEAR)).expect("a late slot skips");
    let image = renderer.read_image().expect("the first frame is unread");
    assert!(image.pixel(4, 4) == [30, 60, 90, 255], "the clear");
    unstall_slot(&mut renderer, 1);
}

#[test]
fn idle_looks_at_every_kept_slot() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(8))) else {
        return;
    };
    draw_image(&mut renderer, &Scene::default(), Vec::new(), CLEAR);
    assert!(renderer.core.gpu_is_idle());
    // The last frame is done, and another slot still holds a buffer that has not ended.
    stall_slot(&mut renderer, 1);
    assert!(!with_short_waits(|| renderer.core.gpu_is_idle()));
    unstall_slot(&mut renderer, 1);
    assert!(renderer.core.gpu_is_idle());
}
