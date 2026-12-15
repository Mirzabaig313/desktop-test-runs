//! The buttons of a mouse other than the primary one, the part of [`App::pointer`] before the
//! gesture: the secondary click ([`BuildCx::on_secondary_click`]) and the back button.
//!
//! A mouse sends every button with one pointer id, and the gesture arena takes a second `Down`
//! of its pointer for one whose `Up` was lost, and any `Up` of it for the end. So these presses
//! never reach it: they are followed here, one at a time, and only while no gesture runs.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::App;
use super::hit_path::{hit_path_into, local};
use crate::accessibility;
use crate::element::ElementId;
use crate::input::{BackEvent, PointerButton, PointerEvent, PointerPhase};
// Named only by the doc links.
#[cfg(doc)]
use crate::view::BuildCx;

/// A press of a button other than the primary one, from its `Down` until it ends.
struct HeldButton {
    pointer: u32,
    button: PointerButton,
    /// The element a secondary press went to: the nearest one under it with a handler.
    target: Option<ElementId>,
}

/// What the app keeps of the buttons other than the primary one.
#[derive(Default)]
pub(super) struct PointerButtons {
    /// The press in progress. There is none while a gesture runs: a primary `Down` ends it.
    held: Option<HeldButton>,
    /// The hit path of a secondary press or release, kept so that a click makes no new list
    /// once it has room. Read only in the call that filled it.
    path: Vec<ElementId>,
}

impl App {
    /// Handles `e` when it is the press or the release of a button other than the primary one,
    /// and returns whether a frame is wanted. `None` for every other event, which goes on to
    /// the gesture: a primary `Down` ends the press held here first, and so does a `Cancel`.
    /// `trusted` is whether the timers a handler sets count from the event's time.
    pub(super) fn other_button(&mut self, e: &PointerEvent, trusted: bool) -> Option<bool> {
        let primary = e.button == PointerButton::Primary;
        match e.phase {
            PointerPhase::Down => {
                self.buttons.held = None;
                if primary {
                    return None;
                }
                self.hold_button(e);
            }
            PointerPhase::Up if !primary => {
                let _at = trusted.then(|| self.clock.dispatch_at(e.time_ns));
                self.release_button(e);
            }
            PointerPhase::Cancel => {
                self.buttons
                    .held
                    .take_if(|held| e.every_pointer || held.pointer == e.id);
                return None;
            }
            PointerPhase::Up | PointerPhase::Move => return None,
        }
        Some(self.wants_frame())
    }

    /// Follows the button `e` presses, unless a gesture runs. A position that is not finite is
    /// on no element, so such a secondary press or release clicks nothing.
    fn hold_button(&mut self, e: &PointerEvent) {
        if self.gesture_runs() {
            return;
        }
        let target = match e.button {
            PointerButton::Secondary => self.secondary_target(e),
            _ => None,
        };
        self.buttons.held = Some(HeldButton {
            pointer: e.id,
            button: e.button,
            target,
        });
    }

    /// Whether the arena follows a gesture. It then takes a `Down` of that gesture's pointer
    /// only, so it refuses at least one of any two ids; with no gesture it takes both.
    fn gesture_runs(&self) -> bool {
        [0, 1].iter().any(|&id| !self.gesture.accepts_down(id))
    }

    /// Ends the press `e` releases, if it is the one held, and does what its button does.
    fn release_button(&mut self, e: &PointerEvent) {
        let released = self
            .buttons
            .held
            .take_if(|held| held.pointer == e.id && held.button == e.button);
        let Some(held) = released else {
            return;
        };
        match held.button {
            PointerButton::Secondary => self.secondary_click(held.target, e),
            PointerButton::Back => {
                if self.can_go_back() {
                    self.back(BackEvent::Invoked);
                }
            }
            PointerButton::Primary | PointerButton::Middle | PointerButton::Forward => {}
        }
    }

    /// The nearest element with a secondary click handler on the hit path under `e`, shown and
    /// enabled or not.
    fn secondary_target(&mut self, e: &PointerEvent) -> Option<ElementId> {
        let tree = self.tree.borrow();
        let (x, y) = (e.x / tree.scale, e.y / tree.scale);
        hit_path_into(&self.hits, &tree, x, y, &mut self.buttons.path);
        self.buttons.path.iter().copied().find(|&id| {
            tree.elements
                .get(id)
                .is_some_and(|el| el.on_secondary_click.is_some())
        })
    }

    /// Runs the handler of `pressed` when the release `e` is on it too, it is shown, not behind
    /// a shown modal element and not disabled, and its enabled value reads true. The value is
    /// read with no borrow held (a memo may run app code) and in the guarded section, so a
    /// panic there is flushed after, as a handler's is.
    fn secondary_click(&mut self, pressed: Option<ElementId>, e: &PointerEvent) {
        let Some(target) = pressed.filter(|_| self.secondary_target(e) == pressed) else {
            return;
        };
        let Some((x, y)) = self.secondary_point(target, e) else {
            return;
        };
        let ran = catch_unwind(AssertUnwindSafe(|| {
            if self.activation_open(target) {
                self.call(target, |el| &mut el.on_secondary_click, |h| h(x, y));
            }
        }));
        self.flush_then_finish(ran);
        self.wipe_if_asked();
    }

    /// Where `e` is in `target`'s local dp, or `None` when `target` takes no click: it is not
    /// shown, is behind a shown modal element, or is disabled.
    fn secondary_point(&self, target: ElementId, e: &PointerEvent) -> Option<(f32, f32)> {
        let tree = self.tree.borrow();
        let open = !accessibility::disabled(tree.elements.get(target)?)
            && accessibility::shown(&tree, &self.hits, target);
        if !open {
            return None;
        }
        let at = (e.x / tree.scale, e.y / tree.scale);
        // A shown element was painted, so it has a placement.
        local(at, self.placements.get(&target).copied())
    }
}
