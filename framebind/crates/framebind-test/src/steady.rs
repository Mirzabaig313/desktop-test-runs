//! Rule 11 as checks: a steady frame makes nothing, and an app at rest asks for nothing.

use framebind_core::testing::AppCounts;

use crate::app::{FRAME_NS, TestApp};
use crate::heap;

/// Frames drawn before the counts are taken: the first lay the text out, subscribe the reads and
/// grow the scene.
const WARM_UP_FRAMES: u32 = 2;

/// Frames that must change nothing.
const STEADY_FRAMES: u32 = 10;

/// What one repainted frame showed.
struct Repainted {
    /// The scene's instance counts, then its capacities.
    shape: Vec<usize>,
    wants_next: bool,
    /// The heap operations `App::frame` made, when the counting allocator is installed.
    heap_ops: Option<u64>,
}

impl TestApp {
    /// A snapshot of the app's counts now: [`AppCounts::of`] on the app.
    pub fn counts(&self) -> AppCounts {
        AppCounts::of(&self.app)
    }

    /// Checks the app asks for nothing at rest: the next frame draws nothing, and no timer or
    /// sleeping ticker has a deadline.
    ///
    /// # Panics
    ///
    /// When the next frame is drawn ("a frame is wanted at rest"), or a deadline is set.
    pub fn assert_at_rest(&mut self) {
        assert!(!self.frame(), "a frame is wanted at rest");
        if let Some(ns) = self.app.next_deadline_ns() {
            panic!("a deadline is set at rest: {ns} ns");
        }
    }

    /// Checks rule 11 for the screen as it is: draws steady frames and asserts that none made
    /// anything. After two warm-up frames it draws ten more, each repainted and its scene given
    /// back to the app, and each must show the same scene in the same room, ask for no next
    /// frame, and leave the reactive, measure and layout counts where they were (the
    /// step-pinning method of `docs/guides/testing.md` section 5). When [`heap::CountingAllocator`] is the binary's global allocator, each
    /// of the ten also counts 0 heap operations. Then the app must be
    /// [at rest](Self::assert_at_rest).
    ///
    /// # Panics
    ///
    /// On the first thing that changed, naming it and the frame.
    pub fn assert_steady(&mut self) {
        for _ in 0..WARM_UP_FRAMES - 1 {
            self.repainted_frame();
        }
        let seen = self.repainted_frame();
        let before = self.counts();
        for n in 1..=STEADY_FRAMES {
            let frame = self.repainted_frame();
            assert!(!frame.wants_next, "frame {n} asks for a next frame");
            assert_eq!(
                frame.shape, seen.shape,
                "frame {n}: the same scene, in the same room"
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

    /// One frame after `repaint_all`, its scene kept and the old one given back to the app.
    fn repainted_frame(&mut self) -> Repainted {
        self.now_ns += FRAME_NS;
        self.app.repaint_all();
        // Only `App::frame` is counted: the clock, `repaint_all`, the comparisons and the scene
        // handed back run outside it, so a counted operation is the app's own.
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
