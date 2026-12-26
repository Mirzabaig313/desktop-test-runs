//! [`App::scroll_input`]: wheel and trackpad scrolling, routed to the handlers of
//! [`BuildCx::on_scroll_input`].

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::App;
use super::handlers::scroll_input_slot;
use super::hit_path::hit_path_into;
use crate::element::ElementId;
use crate::gesture::Axis;
use crate::scroll_input::{AxisScroll, Held, ScrollInput, ScrollInputPhase};
// `BuildCx` is named only by the doc links.
#[cfg(doc)]
use crate::view::BuildCx;

impl App {
    /// Handles one scroll input (physical px): a wheel notch or a trackpad scroll. Returns true
    /// when a frame is wanted, as [`App::pointer`] does.
    ///
    /// An input with a position, delta or velocity that is not finite, or not finite once
    /// converted to dp with the app's scale, is refused: false, and no handler runs.
    ///
    /// **Routing.** The hit path at the position is walked from the innermost element out.
    /// The first element with an [`on_scroll_input`](BuildCx::on_scroll_input) handler along
    /// the axis the delta is larger on (vertical when equal) whose handler returns true takes
    /// the input. A handler that returns false, because its view is at its edge, passes the
    /// input to the element around it (scroll chaining). An input nothing takes does nothing.
    ///
    /// **A trackpad scroll** starts with [`ScrollInputPhase::Begin`], which is routed as above,
    /// with [`AxisScroll::Begin`] and the first move's delta along the handler's axis, so a view
    /// at its edge can refuse a move towards it and pass the scroll outwards. Its deltas are those
    /// of the first move: they pick the axis and with it the handler, and are not applied (a delta
    /// of (0, 0) picks the vertical axis, so a host sends the first non-zero delta). If no handler
    /// takes the begin with its delta, it is offered once more, with a `delta_dp` of 0 ("no
    /// direction"), to the handlers on the path along the axis, outermost first and moving
    /// inwards until one takes it: a view at its edge with nothing around it that can scroll
    /// then takes it and stretches. A begin of delta 0 is offered once. [`App::offer_scroll_begin`] runs the first pass alone. The element that returns
    /// true holds the scroll until its [`ScrollInputPhase::End`]. Each `Update` and the `End` go to
    /// that element only, whatever lies under the pointer by then, and their handlers' results are
    /// not asked. A `Begin` while one is held first ends the held scroll with
    /// `End { velocity_dp: 0.0 }`. An `Update` or `End` with nothing held does nothing. A held
    /// element that was removed gets nothing.
    ///
    /// **A scroll input is not a pointer event.** It never enters the gesture arena, never
    /// presses or taps, and leaves the focus mode as it is. It does not check an element's
    /// [enabled value](BuildCx::bind_enabled): a scroll view is not an activation.
    ///
    /// Timers set by the handlers count from the event's time under the rule of
    /// [`App::pointer`]. A handler that panics stops the routing; the effects it woke run, then
    /// the panic is re-raised (the handler is kept).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn scroll_input(&mut self, input: ScrollInput) -> bool {
        self.run_scroll(input, true) && self.wants_frame()
    }

    /// Offers a trackpad [`ScrollInputPhase::Begin`] to the scroll views along its larger axis,
    /// with the first pass of [`App::scroll_input`] only. Returns true when a handler took it
    /// with the begin's own direction: it then holds the scroll, and the `Update`s and the `End`
    /// go through [`App::scroll_input`].
    ///
    /// Returns false when no handler took it. Nothing is held then, and no handler got the
    /// second pass's offer with a `delta_dp` of 0, so a view at its edge that would have taken
    /// that offer and stretched has not. A host that wants the gesture for something else when
    /// no view scrolls that way (Back, as Safari does at a page's edge) asks here first. It also
    /// returns false, with no handler run, for an input of another phase and for one
    /// [`App::scroll_input`] refuses (a value that is not finite, or not finite in dp). A
    /// `Begin` while a scroll is held first ends that scroll, as [`App::scroll_input`] does.
    ///
    /// The answer is "taken", not "frame wanted": a host that got true asks for a frame itself,
    /// as a handler that took the begin may have stopped what moved or changed what is drawn,
    /// and it does not send the same `Begin` to [`App::scroll_input`], which would end the hold
    /// and route it again.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn offer_scroll_begin(&mut self, input: ScrollInput) -> bool {
        if input.phase != ScrollInputPhase::Begin {
            return false;
        }
        self.run_scroll(input, false) && self.scroll.held.is_some()
    }

    /// Routes `input` with the clock, the effects' flush and the wipe around it. False when the
    /// input is refused and no handler ran. `second_pass` is [`App::take_scroll`]'s.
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
        self.flush_then_finish(ran);
        self.wipe_if_asked();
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

    /// Ends the held scroll, if any, as a release that does not move.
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

    /// Offers `input` to the handlers on the hit path at its position, innermost first, and,
    /// when `second_pass` is set, a begin none took once more with no direction. Returns the
    /// element that took it, with the axis it took it along.
    fn take_scroll(&mut self, input: &ScrollInput, scale: f32, second_pass: bool) -> Option<Held> {
        let axis = input.larger_axis();
        let event = input.along(axis, scale);
        // Taken out so the handlers run with no borrow of `self`; put back with its room kept.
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

    /// The second pass of a begin no handler took with its delta: the handlers on `path` along
    /// the axis get it once more with a `delta_dp` of 0, which means no direction, outermost
    /// first and moving inwards until one takes it. A begin that had no direction is not offered
    /// again.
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

    /// Whether `e` has a scroll handler that follows `axis`: its own axis, or both.
    fn follows_scroll(&self, e: ElementId, axis: Axis) -> bool {
        let tree = self.tree.borrow();
        tree.elements.get(e).is_some_and(|el| {
            el.on_scroll_input.is_some()
                && (el.scroll_input_axis == Axis::Both || el.scroll_input_axis == axis)
        })
    }
}
