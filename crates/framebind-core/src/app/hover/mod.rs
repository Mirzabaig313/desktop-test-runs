//! [`App::hover`], [`App::hover_end`] and [`App::cursor`]: a pointer that is not pressed,
//! routed to the hover handlers of [`BuildCx::on_hover_change`] and the cursors of
//! [`BuildCx::set_cursor`].

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::App;
use super::handlers::hover_slot;
use super::hit_path::hit_path_into;
use crate::cursor::Cursor;
use crate::element::{ElementId, Tree};
use crate::input::{PointerEvent, PointerKind, PointerPhase};
use crate::unwind::{PanicPayload, keep_first_panic};
// `BuildCx` is named only by the doc links.
#[cfg(doc)]
use crate::view::BuildCx;

#[cfg(test)]
mod tests;

/// What the app keeps between hover events.
#[derive(Default)]
pub(super) struct HoverState {
    /// The hit path under the last hover position, innermost first, kept so that a move makes
    /// no new list once it has room. Emptied by [`App::hover_end`]. It can name elements removed
    /// since: [`App::cursor`] skips them.
    path: Vec<ElementId>,
    /// The element whose hover handler was last told the pointer is over it.
    hovered: Option<ElementId>,
    /// The position of the last hover in dp, `None` after [`App::hover_end`] and before any
    /// hover. A frame looks again under it, since a scroll, a layout change or a rebuild moves
    /// what lies under a pointer that has not moved.
    at: Option<(f32, f32)>,
    /// The primary mouse button is down, from its `Down` to its `Up` or a cancel: the hovered
    /// element stays as it was, so a frame does not look again under the kept position.
    pressed: bool,
}

impl HoverState {
    /// Follows the primary mouse button from the app's pointer events.
    pub(super) fn note_pointer(&mut self, e: &PointerEvent) {
        match e.phase {
            PointerPhase::Down if e.kind == PointerKind::Mouse => self.pressed = true,
            PointerPhase::Up | PointerPhase::Cancel => self.pressed = false,
            _ => {}
        }
    }
}

impl App {
    /// Handles the pointer at (`x_px`, `y_px`) physical px, not pressed: a mouse or trackpad
    /// pointer that moved, or came into the window. Returns true when a frame is wanted, as
    /// [`App::pointer`] does; a hover itself asks for one only when a handler's write marks
    /// something for repaint.
    ///
    /// The hit path under the position is found as for a `Down`. The hovered element is the
    /// nearest on it with a [hover handler](BuildCx::on_hover_change). When that is another
    /// element than before, the old one's handler gets `false` and then the new one's gets
    /// `true`. A move inside one hovered element calls nothing and makes no heap operation.
    /// [`App::cursor`] then answers for this path.
    ///
    /// The position is kept. Each frame that paints looks again under it, except while the primary
    /// mouse button is down. The pointer has not moved but a scroll, a layout change or a
    /// rebuild may have moved what is under it: an element that now lies under
    /// it is entered, one that no longer does is left, and the cursor follows. That look makes
    /// no heap operation when the hovered element is the same, and nothing runs at rest. A
    /// handler that panics in it panics out of [`App::frame`] as the handlers of a ticker do.
    ///
    /// A position that is not finite, or not finite once converted to dp with the app's scale,
    /// is refused: false, and nothing changes.
    ///
    /// **A hover is not a pointer event.** It never enters the gesture arena, never presses or
    /// taps, and changes neither the focus, [`Env::press`](crate::Env::press) nor key mode. It does not check an element's [enabled value](BuildCx::bind_enabled). A pointer
    /// that is pressed is the host's [`App::pointer`] events; while the primary mouse button is
    /// down the hovered element stays as it was, a frame's look under the kept position included.
    ///
    /// Timers set by the handlers count from `time_ns` under the rule of [`App::pointer`]. A
    /// handler that panics does not stop the other: both run, the effects they woke run, then
    /// the first panic is re-raised (the handlers are kept).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn hover(&mut self, x_px: f32, y_px: f32, time_ns: i64) -> bool {
        let scale = self.tree.borrow().scale;
        let (x, y) = (x_px / scale, y_px / scale);
        if !(x_px.is_finite() && y_px.is_finite() && x.is_finite() && y.is_finite()) {
            return false;
        }
        let trusted = self.clock.trusts_event_time(time_ns);
        self.clock.note_event_time(time_ns);
        self.hover.at = Some((x, y));
        let hovered = self.hover_target_at(x, y);
        let _at = trusted.then(|| self.clock.dispatch_at(time_ns));
        self.move_hover_to(hovered);
        self.wants_frame()
    }

    /// Looks again under the kept hover position against the boxes the last paint left, for
    /// [`App::frame`] to call after it swaps them in. Nothing without a position.
    pub(super) fn recheck_hover(&mut self) {
        let Some((x, y)) = self.hover.at else { return };
        if self.hover.pressed {
            return;
        }
        let hovered = self.hover_target_at(x, y);
        let moved = catch_unwind(AssertUnwindSafe(|| self.move_hover_to(hovered)));
        if let Err(panic) = moved {
            // The frame has cleared the paint dirt and its panic drops the scene it painted: the
            // dirt comes back, or the next frame would draw nothing.
            self.tree.borrow_mut().paint_dirty = true;
            resume_unwind(panic);
        }
    }

    /// Fills the kept hit path under (`x`, `y`) dp and returns the nearest element on it that has
    /// a hover handler.
    fn hover_target_at(&mut self, x: f32, y: f32) -> Option<ElementId> {
        let tree = self.tree.borrow();
        hit_path_into(&self.hits, &tree, x, y, &mut self.hover.path);
        nearest_with_handler(&tree, &self.hover.path)
    }

    /// The pointer left the window, or is gone: the hovered element's handler gets `false`, and
    /// [`App::cursor`] answers [`Cursor::Default`]. Returns true when a frame is wanted, as
    /// [`App::hover`] does. Does nothing when no element is hovered.
    ///
    /// The handler's timers count from the next frame, as no time is given.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn hover_end(&mut self) -> bool {
        self.hover.path.clear();
        self.hover.at = None;
        self.move_hover_to(None);
        self.wants_frame()
    }

    /// The cursor in force after the last [`App::hover`]: the nearest element on the hit path
    /// under the pointer that set one with [`BuildCx::set_cursor`], whether or not it has a hover
    /// handler; [`Cursor::Default`] when none did, after [`App::hover_end`], and before any
    /// hover. The host reads it after each hover and draws the platform's cursor of that shape.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn cursor(&self) -> Cursor {
        let tree = self.tree.borrow();
        self.hover
            .path
            .iter()
            .find_map(|&e| tree.elements.get(e)?.cursor)
            .unwrap_or_default()
    }

    /// Makes `target` the hovered element: the old one's handler gets `false`, then the new one's
    /// gets `true`; nothing when they are the same. A removed old element gets no call: `call`
    /// finds no handler for a dead id, and ids are generational, so a new element never takes its
    /// place. Each handler runs in its own `catch_unwind`, the first panic is raised after the
    /// effects they woke have run.
    fn move_hover_to(&mut self, target: Option<ElementId>) {
        let previous = self.hover.hovered;
        if previous == target {
            return;
        }
        self.hover.hovered = target;
        let mut panic: Option<PanicPayload> = None;
        for (element, inside) in [(previous, false), (target, true)] {
            let Some(element) = element else { continue };
            let ran = catch_unwind(AssertUnwindSafe(|| {
                self.call(element, hover_slot, |h| h(inside));
            }));
            if let Err(p) = ran {
                keep_first_panic(&mut panic, p);
            }
        }
        self.flush_then_finish(panic.map_or(Ok(()), Err));
        self.wipe_if_asked();
    }
}

/// The first element of `path` (innermost first) that has a hover handler.
fn nearest_with_handler(tree: &Tree, path: &[ElementId]) -> Option<ElementId> {
    path.iter().copied().find(|&e| {
        tree.elements
            .get(e)
            .is_some_and(|el| el.on_hover_change.is_some())
    })
}
