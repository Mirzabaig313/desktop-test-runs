//! An element whose value the user raises or lowers: [`BuildCx::on_adjust`].

use super::{BuildCx, owned};
use crate::element::{AdjustHandler, ElementId};
use crate::semantics::Adjust;

impl BuildCx<'_> {
    /// Makes `e` adjustable, as a slider or a stepper is. `f` gets each request as an [`Adjust`]
    /// and moves the value. The element's [`Semantics::range`](crate::Semantics::range) says where
    /// the value is.
    ///
    /// - **An accessibility service** can increment, decrement and set the value. A set value is
    ///   clamped into the range, and one that is not finite is refused.
    /// - **Keys** while `e` has the focus, without modifiers: Right and Up increment, Left and Down
    ///   decrement, Home and End set the ends, Page Up and Page Down move by a tenth of the range.
    ///   A held key repeats. A [claim](Self::on_key) comes first. The arrows do not move the focus
    ///   then.
    ///
    /// `e` becomes a Tab stop. Nothing reaches `f` while `e` has no usable range (finite numbers
    /// with the min below the max), is [disabled](crate::Semantics::disabled) or hidden, or has an
    /// [enabled value](Self::bind_enabled) that reads false. The keys then go on as if `e` were not
    /// adjustable.
    ///
    /// A later call replaces the handler.
    pub fn on_adjust(&mut self, e: ElementId, f: impl FnMut(Adjust) + 'static) {
        let handler: AdjustHandler = Box::new(owned(f));
        self.set_handler(e, handler, |el| &mut el.rare.on_adjust);
    }
}
