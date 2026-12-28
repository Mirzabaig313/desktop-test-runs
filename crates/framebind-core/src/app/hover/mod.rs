//! A pointer that is not pressed, routed to the hover handlers of [`BuildCx::on_hover_change`] and
//! the cursors of [`BuildCx::set_cursor`].

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::App;
use super::handlers::hover_slot;
use super::hit_path::hit_path_into;
use crate::cursor::Cursor;
use crate::element::{ElementId, Tree};
use crate::input::{PointerEvent, PointerKind, PointerPhase};
use crate::unwind::{PanicPayload, keep_first_panic};
#[cfg(doc)]
use crate::view::BuildCx;

#[cfg(test)]
mod tests;

/// What the app keeps between hover events.
#[derive(Default)]
pub(super) struct HoverState {
    /// The hit path under the last position, innermost first. It may name elements removed since.
    path: Vec<ElementId>,
    /// The element whose handler was last told that the pointer is over it.
    hovered: Option<ElementId>,
    /// The last position in dp. A frame looks again under it, since a scroll or a layout change
    /// moves what lies under a pointer at rest.
    at: Option<(f32, f32)>,
    /// Whether the primary mouse button is down. The hovered element does not change then.
    pressed: bool,
}

impl HoverState {
    pub(super) fn note_pointer(&mut self, e: &PointerEvent) {
        match e.phase {
            PointerPhase::Down if e.kind == PointerKind::Mouse => self.pressed = true,
            PointerPhase::Up | PointerPhase::Cancel => self.pressed = false,
            _ => {}
        }
    }
}

impl App {
    /// Handles a mouse or trackpad pointer that is not pressed, at (`x_px`, `y_px`) in physical px.
    /// Returns whether a frame is wanted.
    ///
    /// The hovered element is the nearest one under the position with a [hover
    /// handler](BuildCx::on_hover_change). When it changes, the old one's handler gets `false`,
    /// then the new one's gets `true`. [`App::cursor`] answers for this position.
    ///
    /// Each frame that paints looks again under the last position, since a scroll or a layout
    /// change may have moved what lies there. Nothing changes while the primary mouse button is
    /// down.
    ///
    /// A position that is not finite, in px or in dp, is refused: false, and nothing changes.
    ///
    /// A hover never enters the gesture arena and never presses or taps. It changes neither the
    /// focus, [`Env::press`](crate::Env::press) nor key mode, and ignores an element's [enabled
    /// value](BuildCx::bind_enabled).
    ///
    /// Timers set by the handlers count from `time_ns` under the rule of [`App::pointer`]. If a
    /// handler panics, the other one and the effects still run, then the first panic is raised
    /// again.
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

    /// Looks again under the last hover position, for [`App::frame`] after a paint.
    pub(super) fn recheck_hover(&mut self) {
        let Some((x, y)) = self.hover.at else { return };
        if self.hover.pressed {
            return;
        }
        let hovered = self.hover_target_at(x, y);
        self.move_hover_to(hovered);
    }

    /// Fills the kept hit path under (`x`, `y`) dp and returns the nearest element on it with a
    /// hover handler.
    fn hover_target_at(&mut self, x: f32, y: f32) -> Option<ElementId> {
        let tree = self.tree.borrow();
        hit_path_into(&self.hits, &tree, x, y, &mut self.hover.path);
        nearest_with_handler(&tree, &self.hover.path)
    }

    /// The pointer left the window: the hovered element's handler gets `false`, and [`App::cursor`]
    /// answers [`Cursor::Default`]. Returns whether a frame is wanted. The handler's timers count
    /// from the next frame.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn hover_end(&mut self) -> bool {
        self.hover.path.clear();
        self.hover.at = None;
        self.move_hover_to(None);
        self.wants_frame()
    }

    /// The cursor for the last [`App::hover`]: that of the nearest element under the pointer that
    /// set one with [`BuildCx::set_cursor`], or [`Cursor::Default`]. The host reads it after each
    /// hover.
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

    /// Makes `target` the hovered element and calls both handlers. A removed old element gets no
    /// call. The first panic is raised after the effects have run.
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
        self.finish_then_wipe(panic.map_or(Ok(()), Err));
    }
}

fn nearest_with_handler(tree: &Tree, path: &[ElementId]) -> Option<ElementId> {
    path.iter().copied().find(|&e| {
        tree.elements
            .get(e)
            .is_some_and(|el| el.rare.on_hover_change.is_some())
    })
}
