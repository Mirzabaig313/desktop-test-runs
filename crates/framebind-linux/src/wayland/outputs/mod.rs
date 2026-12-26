//! The compositor's outputs and the integer scale each one gives (`wl_output.scale`), which a
//! window takes from the outputs it is on when the compositor offers no scale of its own
//! (`wayland::scale`). An output is known by its global's name in the registry.
//!
//! A compositor's numbers are hostile input (guideline 38): a scale outside
//! 1..=[`MAX_INTEGER_SCALE`] is refused and the output keeps its last one, and at most
//! [`MAX_OUTPUTS`] outputs are kept: one past the bound is not kept and never bound, even after
//! another goes, so a window on it takes no scale from it.

#[cfg(test)]
mod tests;

/// The most outputs the host keeps. A further output is refused and never bound.
pub(crate) const MAX_OUTPUTS: usize = 16;

/// The largest integer scale the host takes from an output or a surface: the largest display
/// scale the host takes (`framebind_host::host::viewport::MAX_DISPLAY_SCALE`).
pub(crate) const MAX_INTEGER_SCALE: u32 = 16;

/// `factor`, an integer scale the compositor sent, when it lies in 1..=[`MAX_INTEGER_SCALE`].
pub(crate) fn integer_scale(factor: i32) -> Option<u32> {
    u32::try_from(factor)
        .ok()
        .filter(|factor| (1..=MAX_INTEGER_SCALE).contains(factor))
}

/// The outputs the compositor announced, each with its integer scale.
#[derive(Debug, Default)]
pub(crate) struct Outputs {
    /// Each output's global name and scale, at most [`MAX_OUTPUTS`].
    list: Vec<(u32, u32)>,
}

impl Outputs {
    /// Keeps the output `name`, at scale 1 until it sends one. False, with nothing kept, for a
    /// name already kept or at the bound.
    pub(crate) fn added(&mut self, name: u32) -> bool {
        if self.list.len() >= MAX_OUTPUTS || self.scale_of(name).is_some() {
            return false;
        }
        self.list.push((name, 1));
        true
    }

    /// Forgets the output `name`; false when it was not kept.
    pub(crate) fn removed(&mut self, name: u32) -> bool {
        let before = self.list.len();
        self.list.retain(|(kept, _)| *kept != name);
        self.list.len() != before
    }

    /// The output `name` sent `factor`. True when its scale changed; a factor out of range, or
    /// an output not kept, changes nothing.
    pub(crate) fn scale_sent(&mut self, name: u32, factor: i32) -> bool {
        let Some(factor) = integer_scale(factor) else {
            return false;
        };
        let Some((_, scale)) = self.list.iter_mut().find(|(kept, _)| *kept == name) else {
            return false;
        };
        std::mem::replace(scale, factor) != factor
    }

    /// The largest scale of the outputs kept, 1 with none: the first guess of a window's scale
    /// before its surface is on an output (`wayland::scale`).
    pub(crate) fn largest_scale(&self) -> u32 {
        self.list.iter().map(|(_, scale)| *scale).max().unwrap_or(1)
    }

    /// The scale of the output `name`, or `None` when it is not kept.
    pub(crate) fn scale_of(&self, name: u32) -> Option<u32> {
        self.list
            .iter()
            .find(|(kept, _)| *kept == name)
            .map(|(_, scale)| *scale)
    }
}
