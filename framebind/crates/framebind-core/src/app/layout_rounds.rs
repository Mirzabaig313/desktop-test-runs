//! The layout rounds of a frame: lay out, write the frame signals that moved, flush what they
//! drive, and again while that changes the layout, a bounded number of times in a frame and
//! over the frames that go on with a layout cut off there.

use framebind_layout::Frame as LayoutFrame;

use super::{App, FRAME_EPSILON_DP, Measurer};
use crate::element::Tree;

/// Layout-and-publish rounds per frame: a frame signal whose effects keep changing the layout
/// is cut off after this many.
const MAX_LAYOUT_ROUNDS: usize = 3;

/// The frames in a row that may go on with a layout cut off at [`MAX_LAYOUT_ROUNDS`] while
/// nothing but such frames is wanted. Past them the app rests with the layout as it is, so one
/// that never settles keeps no app awake by itself, not even beside a layout that reads the
/// frame time, which each of those frames changes.
const MAX_CONTINUED_FRAMES: u8 = 8;

/// Whether `old` and `new` differ by more than [`FRAME_EPSILON_DP`] in any coordinate.
fn moved(old: LayoutFrame, new: LayoutFrame) -> bool {
    let differs = |a: f32, b: f32| {
        if a.is_nan() || b.is_nan() {
            a.is_nan() != b.is_nan()
        } else {
            a != b && (a - b).abs() > FRAME_EPSILON_DP
        }
    };
    differs(old.x, new.x) || differs(old.y, new.y) || differs(old.w, new.w) || differs(old.h, new.h)
}

impl App {
    /// Whether the frame that starts now is wanted only to go on with a layout the last one cut
    /// off. Asked before the frame writes or runs anything: what its own frame time changes is
    /// then no reason for it, and plugin work that waits for its delivery is one.
    pub(super) fn only_continues_layout(&self) -> bool {
        self.frames_unpublished && !self.wants_frame_otherwise() && !self.plugin_work_pending()
    }

    /// Lays out (when dirty), then publishes the frame signals that moved and flushes what
    /// they drive, which may dirty the layout again: at most [`MAX_LAYOUT_ROUNDS`] rounds. When
    /// the layout still moves a signal after the last round, the tree is laid out once more
    /// (so the paint matches it), that signal keeps its older frame, and the frame reports
    /// `effects_capped`.
    ///
    /// The next frame then goes on with the publishing even when its layout is clean, and is
    /// wanted for it. It counts towards [`MAX_CONTINUED_FRAMES`] when nothing else wanted it
    /// (`only_continues`, see [`App::only_continues_layout`]), whatever its own frame time then
    /// dirtied, and when its layout is clean. A frame wanted for something else whose layout is
    /// dirty starts the count again, so a long fling uses none of them up. The rounds' own
    /// layouts never do: that would keep the app awake.
    pub(super) fn layout_and_publish(&mut self, only_continues: bool) {
        let continues = std::mem::take(&mut self.frames_unpublished);
        let laid_out = self.layout();
        if only_continues || (continues && !laid_out) {
            self.continued_frames += 1;
        } else if laid_out {
            self.continued_frames = 0;
        } else {
            return;
        }
        if !self.publish_settles() {
            self.capped.set(true);
            self.frames_unpublished = self.continued_frames < MAX_CONTINUED_FRAMES;
        }
    }

    /// The rounds of [`App::layout_and_publish`], after its first layout: whether the layout
    /// settled, with every frame signal at its element's frame.
    fn publish_settles(&mut self) -> bool {
        for _ in 0..MAX_LAYOUT_ROUNDS {
            if !self.publish_frames(true) {
                return true;
            }
            self.flush();
            if !self.layout() {
                return true;
            }
        }
        !self.publish_frames(false)
    }

    /// Whether some frame signal differs from its element's frame; writes them when `write`.
    fn publish_frames(&self, write: bool) -> bool {
        let pending = self.tree.borrow_mut().frame_signals();
        if pending.is_empty() {
            return false;
        }
        // No tree borrow is held here: `set` only queues effects, which run at the flush.
        self.rt.enter(|| {
            let mut any = false;
            for (s, frame) in pending {
                if s.try_get_untracked().is_some_and(|old| moved(old, frame)) {
                    any = true;
                    if !write {
                        break;
                    }
                    s.set(frame);
                }
            }
            any
        })
    }

    /// Lays out the tree when it is dirty. Returns whether it did.
    fn layout(&mut self) -> bool {
        let mut tree = self.tree.borrow_mut();
        if !tree.layout_dirty {
            return false;
        }
        let s = tree.scale;
        let text_adjust = tree.text_adjust();
        let available = (self.viewport.0 as f32 / s, self.viewport.1 as f32 / s);
        let root = tree.root.and_then(|r| tree.elements.get(r)).map(|e| e.node);
        if let Some(root) = root {
            let Tree {
                elements,
                layout,
                measure_calls,
                ..
            } = &mut *tree;
            let mut m = Measurer {
                elements,
                text: &mut self.text,
                scale: s,
                text_adjust,
                calls: measure_calls,
            };
            layout.compute(root, available, &mut m);
        }
        // Levels past layout's depth cap were left out: the host's log hears of it.
        let cuts = tree.layout.take_depth_cuts();
        if cuts > 0 {
            self.warnings.note("LayoutTooDeep", u64::from(cuts));
        }
        tree.layout_dirty = false;
        tree.layout_passes += 1;
        true
    }
}
