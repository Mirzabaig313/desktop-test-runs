//! Checks that a steady screen does no work and that an app at rest wants no frame.

use framebind_core::testing::AppCounts;

use crate::app::{FRAME_NS, TestApp};
use crate::heap;

#[cfg(test)]
mod tests;

/// Frames drawn before counting starts. The last two are the references of the two scene buffers.
const WARM_UP_FRAMES: u32 = 3;

const STEADY_FRAMES: u32 = 10;

/// Whether steady frame `n` (from 1) shows the same scene in buffers of the same capacity.
///
/// `references` holds the shapes of the last two warm-up frames, the last one first. The counts
/// must equal the last frame's. The capacities must equal those of the frame two before, because
/// frames take turns in two scene buffers, and one of them may have grown in a busier frame.
fn same_scene(references: &[Vec<usize>; 2], n: u32, shape: &[usize]) -> bool {
    let half = shape.len() / 2;
    let (counts, room) = shape.split_at(half);
    let same_buffer = &references[(n % 2) as usize];
    counts == &references[0][..half] && room == &same_buffer[half..]
}

struct Repainted {
    /// The scene's instance counts, then its capacities.
    shape: Vec<usize>,
    wants_next: bool,
    /// The heap operations of `App::frame`. `None` without the counting allocator.
    heap_ops: Option<u64>,
}

impl TestApp {
    /// The app's counts now.
    pub fn counts(&self) -> AppCounts {
        AppCounts::of(&self.app)
    }

    /// Checks that the next frame draws nothing and that no timer or sleeping ticker is waiting.
    ///
    /// # Panics
    ///
    /// When the app wants a frame or has a deadline.
    pub fn assert_at_rest(&mut self) {
        assert!(!self.frame(), "a frame is wanted at rest");
        if let Some(ns) = self.app.next_deadline_ns() {
            panic!("a deadline is set at rest: {ns} ns");
        }
    }

    /// Checks that drawing the screen again does no new work.
    ///
    /// After three warm-up frames it draws ten more. Each must show the same scene, ask for no next
    /// frame, and create no reactive node, measure nothing and lay nothing out. With
    /// [`heap::CountingAllocator`] as the binary's global allocator, each must also make no heap
    /// operation. Then the app must be [at rest](Self::assert_at_rest).
    ///
    /// # Panics
    ///
    /// On the first thing that changed, with its name and the frame.
    pub fn assert_steady(&mut self) {
        for _ in 0..WARM_UP_FRAMES - 2 {
            self.repainted_frame();
        }
        let older = self.repainted_frame().shape;
        let last = self.repainted_frame().shape;
        let references = [last, older];
        let before = self.counts();
        for n in 1..=STEADY_FRAMES {
            let frame = self.repainted_frame();
            assert!(!frame.wants_next, "frame {n} asks for a next frame");
            assert!(
                same_scene(&references, n, &frame.shape),
                "frame {n}: the same scene, in the same room: {:?}, after {references:?}",
                frame.shape
            );
            if let Some(ops) = frame.heap_ops {
                assert_eq!(ops, 0, "frame {n}: {ops} heap operations");
            }
            let now = self.counts();
            assert_eq!(
                now.live_reactive_nodes, before.live_reactive_nodes,
                "frame {n}: no reactive node made"
            );
            assert_eq!(
                now.measure_calls, before.measure_calls,
                "frame {n}: nothing measured again"
            );
            assert_eq!(
                now.layout_passes, before.layout_passes,
                "frame {n}: nothing laid out again"
            );
        }
        self.assert_at_rest();
    }

    /// Draws one frame after `repaint_all` and gives the old scene back to the app.
    fn repainted_frame(&mut self) -> Repainted {
        self.now_ns += FRAME_NS;
        self.app.repaint_all();
        // Only `App::frame` is counted, so every counted operation is the app's own.
        let (now, app) = (self.now_ns, &mut self.app);
        let (drawn, heap_ops) = heap::count_if_installed(|| app.frame(now));
        let Some(drawn) = drawn else {
            panic!("repaint_all did not make the next frame draw");
        };
        let shape = drawn
            .scene
            .instance_counts()
            .into_iter()
            .chain(drawn.scene.instance_capacities())
            .collect();
        let wants_next = drawn.wants_next;
        let old = std::mem::replace(&mut self.scene, drawn.scene);
        self.app.recycle_scene(old);
        self.wants_next = wants_next;
        Repainted {
            shape,
            wants_next,
            heap_ops,
        }
    }
}
