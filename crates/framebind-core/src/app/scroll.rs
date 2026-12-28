//! Wheel and trackpad scrolling, routed to the handlers of [`BuildCx::on_scroll_input`].

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::App;
use super::handlers::scroll_input_slot;
use super::hit_path::hit_path_into;
use crate::element::ElementId;
use crate::gesture::Axis;
use crate::scroll_input::{AxisScroll, Held, ScrollInput, ScrollInputPhase};
#[cfg(doc)]
use crate::view::BuildCx;

impl App {
    /// Handles a wheel notch or a trackpad scroll, in physical px. Returns whether a frame is
    /// wanted.
    ///
    /// An input with a position, delta or velocity that is not finite, in px or in dp, is refused:
    /// false, and no handler runs.
    ///
    /// **Routing.** The hit path at the position is walked from the innermost element out. The
    /// input goes to the [`on_scroll_input`](BuildCx::on_scroll_input) handlers along the axis with
    /// the larger delta (vertical when equal) until one returns true. A view at its edge returns
    /// false and so passes the input outwards.
    ///
    /// **A trackpad scroll** starts with [`ScrollInputPhase::Begin`], which carries the first
    /// move's delta. The delta picks the axis and the handler and is not applied. A host sends the
    /// first delta that is not zero. If no handler takes the begin, it is offered once more with a
    /// `delta_dp` of 0, outermost first, so that a view at its edge can take it and stretch.
    ///
    /// The element that took the begin holds the scroll until [`ScrollInputPhase::End`] and gets
    /// every `Update` and the `End`, whatever lies under the pointer by then. A `Begin` while a
    /// scroll is held first ends that one with a velocity of 0. An `Update` or `End` with nothing
    /// held does nothing.
    ///
    /// A scroll input never enters the gesture arena, never presses or taps, and leaves the focus
    /// mode as it is. It ignores an element's [enabled value](BuildCx::bind_enabled).
    ///
    /// Timers set by the handlers count from the event's time under the rule of [`App::pointer`]. A
    /// handler that panics stops the routing. The effects it woke run, then the panic is raised
    /// again.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn scroll_input(&mut self, input: ScrollInput) -> bool {
        self.run_scroll(input, true) && self.wants_frame()
    }

    /// Offers a trackpad [`ScrollInputPhase::Begin`] to the scroll views as [`App::scroll_input`]
    /// does, but without the second offer. Returns whether a handler took it. That handler then
    /// holds the scroll, and the `Update`s and the `End` go through [`App::scroll_input`].
    ///
    /// For a host that uses the gesture for something else when no view scrolls that way, such as
    /// Back at a page's edge. Returns false with no handler run for another phase and for an input
    /// [`App::scroll_input`] refuses. A `Begin` while a scroll is held first ends that scroll.
    ///
    /// After true the host asks for a frame itself, and must not send the same `Begin` to
    /// [`App::scroll_input`].
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn offer_scroll_begin(&mut self, input: ScrollInput) -> bool {
        if input.phase != ScrollInputPhase::Begin {
            return false;
        }
        self.run_scroll(input, false) && self.scroll.held.is_some()
    }

    /// Routes `input` with the clock, the flush and the wipe around it. False when the input is
    /// refused and no handler ran.
    fn run_scroll(&mut self, input: ScrollInput, second_pass: bool) -> bool {
        let scale = self.tree.borrow().scale;
        if !input.is_usable(scale) {
            return false;
        }
        let trusted = self.clock.trusts_event_time(input.time_ns);
        self.clock.note_event_time(input.time_ns);
        self.pending_step.set(None);
        let _at = trusted.then(|| self.clock.dispatch_at(input.time_ns));
        let ran = catch_unwind(AssertUnwindSafe(|| {
            self.route_scroll(input, scale, second_pass);
        }));
        self.finish_then_wipe(ran);
        true
    }

    fn route_scroll(&mut self, input: ScrollInput, scale: f32, second_pass: bool) {
        match input.phase {
            ScrollInputPhase::Step => {
                self.take_scroll(&input, scale, second_pass);
            }
            ScrollInputPhase::Begin => {
                self.end_held_scroll();
                self.scroll.held = self.take_scroll(&input, scale, second_pass);
            }
            ScrollInputPhase::Update => {
                if let Some(held) = self.scroll.held {
                    self.send_held_scroll(held, input.along(held.axis, scale));
                }
            }
            ScrollInputPhase::End { .. } => {
                if let Some(held) = self.scroll.held.take() {
                    self.send_held_scroll(held, input.along(held.axis, scale));
                }
            }
        }
    }

    /// Ends the held scroll, if any, with no velocity.
    fn end_held_scroll(&mut self) {
        if let Some(held) = self.scroll.held.take() {
            self.send_held_scroll(held, AxisScroll::End { velocity_dp: 0.0 });
        }
    }

    fn send_held_scroll(&self, held: Held, event: AxisScroll) {
        self.call(held.element, scroll_input_slot, |h| {
            h(event);
        });
    }

    /// Offers `input` to the handlers on the hit path, innermost first. With `second_pass`, a begin
    /// none took is offered once more with no direction.
    fn take_scroll(&mut self, input: &ScrollInput, scale: f32, second_pass: bool) -> Option<Held> {
        let axis = input.larger_axis();
        let event = input.along(axis, scale);
        // Taken out so that the handlers run with no borrow of `self`. Put back to keep its room.
        let mut path = std::mem::take(&mut self.scroll.path);
        {
            let tree = self.tree.borrow();
            let (x, y) = (input.x_px / scale, input.y_px / scale);
            hit_path_into(&self.hits, &tree, x, y, &mut path);
        }
        let mut taken = None;
        for &element in &path {
            if !self.follows_scroll(element, axis) {
                continue;
            }
            let mut moved = false;
            self.call(element, scroll_input_slot, |h| moved = h(event));
            if moved {
                taken = Some(Held { element, axis });
                break;
            }
        }
        if taken.is_none() && second_pass {
            taken = self.offer_without_direction(event, &path, axis);
        }
        path.clear();
        self.scroll.path = path;
        taken
    }

    /// The second pass of a begin no handler took: offers it with a `delta_dp` of 0, outermost
    /// first. A begin that had no direction is not offered again.
    fn offer_without_direction(
        &mut self,
        event: AxisScroll,
        path: &[ElementId],
        axis: Axis,
    ) -> Option<Held> {
        let AxisScroll::Begin { delta_dp } = event else {
            return None;
        };
        if delta_dp == 0.0 {
            return None;
        }
        for &element in path.iter().rev() {
            if !self.follows_scroll(element, axis) {
                continue;
            }
            let mut moved = false;
            self.call(element, scroll_input_slot, |h| {
                moved = h(AxisScroll::Begin { delta_dp: 0.0 });
            });
            if moved {
                return Some(Held { element, axis });
            }
        }
        None
    }

    fn follows_scroll(&self, e: ElementId, axis: Axis) -> bool {
        let tree = self.tree.borrow();
        tree.elements.get(e).is_some_and(|el| {
            el.rare.on_scroll_input.is_some()
                && (el.rare.scroll_input_axis == Axis::Both || el.rare.scroll_input_axis == axis)
        })
    }
}
