//! The buttons of a mouse other than the primary one: the secondary click
//! ([`BuildCx::on_secondary_click_at`]) and the back button.
//!
//! A mouse sends every button with one pointer id, and the gesture arena would take a second `Down`
//! or `Up` of that pointer for its own. These presses therefore never reach it. They are followed
//! here, one at a time, and only while no gesture runs.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::App;
use super::handlers::secondary_click_slot;
use super::hit_path::{hit_path_into, local};
use crate::accessibility;
use crate::element::{ElementId, Tree};
use crate::input::{BackEvent, PointerButton, PointerEvent, PointerKind, PointerPhase};
#[cfg(doc)]
use crate::view::{BuildCx, Env};

/// A press of a button other than the primary one, from its `Down` until it ends.
struct HeldButton {
    pointer: u32,
    button: PointerButton,
    /// The nearest element under a secondary press with a handler.
    target: Option<ElementId>,
}

/// The state of the buttons other than the primary one.
#[derive(Default)]
pub(super) struct PointerButtons {
    /// The press in progress. A primary `Down` ends it.
    held: Option<HeldButton>,
    /// The hit path of the last secondary press or release, kept for its room.
    path: Vec<ElementId>,
}

/// The element a secondary press on `path` writes to [`Env::press`]: the nearest one with a tap or
/// press handler, as for a touch, or else the innermost one.
fn pressed_on(tree: &Tree, path: &[ElementId]) -> Option<ElementId> {
    let takes_press = |id: &ElementId| {
        tree.elements.get(*id).is_some_and(|el| {
            el.rare.on_tap.is_some()
                || el.rare.on_tap_at.is_some()
                || el.rare.on_double_tap_at.is_some()
                || el.rare.on_press.is_some()
        })
    };
    path.iter()
        .copied()
        .find(takes_press)
        .or(path.first().copied())
}

impl App {
    /// Handles the press or release of a button other than the primary one and returns whether a
    /// frame is wanted. `None` for every other event, which goes on to the gesture. `trusted` tells
    /// whether timers may count from the event's time.
    pub(super) fn other_button(&mut self, e: &PointerEvent, trusted: bool) -> Option<bool> {
        let primary = e.button == PointerButton::Primary;
        match e.phase {
            PointerPhase::Down => {
                self.buttons.held = None;
                if primary {
                    return None;
                }
                let _at = trusted.then(|| self.clock.dispatch_at(e.time_ns));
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

    /// Writes to [`Env::touch_input`] whether the user acts with a finger or a pen.
    pub(super) fn note_input(&self, touch: bool) {
        let last = self.env.touch_input;
        self.rt.enter(|| {
            if last.get_untracked() != touch {
                last.set(touch);
            }
        });
    }

    /// Follows the button `e` presses, unless a gesture runs, and tells the widgets of a secondary
    /// press. A press at a position that is not finite is on no element.
    fn hold_button(&mut self, e: &PointerEvent) {
        self.gesture.forget_tap();
        if self.gesture.is_running() {
            return;
        }
        let on_screen = e.button == PointerButton::Secondary && e.x.is_finite() && e.y.is_finite();
        let target = if on_screen {
            self.secondary_target(e)
        } else {
            None
        };
        self.buttons.held = Some(HeldButton {
            pointer: e.id,
            button: e.button,
            target,
        });
        if on_screen {
            // `secondary_target` has filled the path.
            let pressed = pressed_on(&self.tree.borrow(), &self.buttons.path);
            self.note_input(e.kind != PointerKind::Mouse);
            self.note_press(pressed);
            self.flush_then_wipe();
        }
    }

    /// Ends the held press if `e` releases it, and does what its button does.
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

    /// The nearest element under `e` with a secondary click handler, shown and enabled or not.
    fn secondary_target(&mut self, e: &PointerEvent) -> Option<ElementId> {
        let tree = self.tree.borrow();
        let (x, y) = (e.x / tree.scale, e.y / tree.scale);
        hit_path_into(&self.hits, &tree, x, y, &mut self.buttons.path);
        self.buttons.path.iter().copied().find(|&id| {
            tree.elements
                .get(id)
                .is_some_and(|el| el.rare.on_secondary_click_at.is_some())
        })
    }

    /// Runs the handler of `pressed` when the release `e` is on it too and it takes clicks. The
    /// enabled value may run app code, so it is read inside the guarded section with no borrow
    /// held.
    fn secondary_click(&mut self, pressed: Option<ElementId>, e: &PointerEvent) {
        let Some(target) = pressed.filter(|_| self.secondary_target(e) == pressed) else {
            return;
        };
        let Some((x, y)) = self.secondary_point(target, e) else {
            return;
        };
        let ran = catch_unwind(AssertUnwindSafe(|| {
            if self.activation_open(target) {
                self.call(target, secondary_click_slot, |h| h(x, y));
            }
        }));
        self.finish_then_wipe(ran);
    }

    /// Where `e` is in `target`'s local dp, or `None` when `target` is hidden, disabled or behind a
    /// modal element.
    fn secondary_point(&self, target: ElementId, e: &PointerEvent) -> Option<(f32, f32)> {
        let tree = self.tree.borrow();
        let open = !accessibility::disabled(tree.elements.get(target)?)
            && accessibility::shown(&tree, &self.hits, target);
        if !open {
            return None;
        }
        let at = (e.x / tree.scale, e.y / tree.scale);
        local(at, self.placements.get(&target).copied())
    }
}
