//! The compositor's outputs and their integer scales. Scales out of range are refused, and the
//! number of outputs is limited.

#[cfg(test)]
mod tests;

/// Outputs past this are never bound.
pub(crate) const MAX_OUTPUTS: usize = 16;

/// The host's `MAX_DISPLAY_SCALE`.
pub(crate) const MAX_INTEGER_SCALE: u32 = 16;

/// `None` if `factor` is out of range.
pub(crate) fn integer_scale(factor: i32) -> Option<u32> {
    u32::try_from(factor)
        .ok()
        .filter(|factor| (1..=MAX_INTEGER_SCALE).contains(factor))
}

#[derive(Debug, Default)]
pub(crate) struct Outputs {
    /// The registry name and the scale of each output.
    list: Vec<(u32, u32)>,
}

impl Outputs {
    /// Adds the output `name` at scale 1. False if it is there already or there are too many.
    pub(crate) fn added(&mut self, name: u32) -> bool {
        if self.list.len() >= MAX_OUTPUTS || self.scale_of(name).is_some() {
            return false;
        }
        self.list.push((name, 1));
        true
    }

    /// False if the output was not kept.
    pub(crate) fn removed(&mut self, name: u32) -> bool {
        let before = self.list.len();
        self.list.retain(|(kept, _)| *kept != name);
        self.list.len() != before
    }

    /// True if the scale changed.
    pub(crate) fn scale_sent(&mut self, name: u32, factor: i32) -> bool {
        let Some(factor) = integer_scale(factor) else {
            return false;
        };
        let Some((_, scale)) = self.list.iter_mut().find(|(kept, _)| *kept == name) else {
            return false;
        };
        std::mem::replace(scale, factor) != factor
    }

    /// The guess for a window that is not on an output yet. 1 without any output.
    pub(crate) fn largest_scale(&self) -> u32 {
        self.list.iter().map(|(_, scale)| *scale).max().unwrap_or(1)
    }

    pub(crate) fn scale_of(&self, name: u32) -> Option<u32> {
        self.list
            .iter()
            .find(|(kept, _)| *kept == name)
            .map(|(_, scale)| *scale)
    }
}
