//! How much of the view the soft keyboard covers.

/// A keyboard at the screen's bottom can miss it by a rounding error.
const ROUNDING_PX: f32 = 1.0;

/// In physical px down from the view's top, as the shell sent them.
#[derive(Clone, Copy)]
pub(crate) struct KeyboardPlace {
    pub(crate) view_height: f32,
    /// More than `view_height` when the window ends above the screen's bottom.
    pub(crate) screen_bottom: f32,
    pub(crate) top: f32,
    pub(crate) bottom: f32,
}

impl KeyboardPlace {
    /// The height covered at the view's bottom edge, rounded up. 0 for a keyboard that floats above
    /// the screen's bottom, for one of no height and for a value that is not finite.
    pub(crate) fn covered_px(self) -> i32 {
        let Self {
            view_height,
            screen_bottom,
            top,
            bottom,
        } = self;
        let finite = [view_height, screen_bottom, top, bottom]
            .iter()
            .all(|v| v.is_finite());
        let docked = bottom > top && bottom + ROUNDING_PX >= screen_bottom;
        if !finite || !docked || view_height <= 0.0 {
            return 0;
        }
        (view_height - top).clamp(0.0, view_height).ceil() as i32
    }
}

#[cfg(test)]
mod tests;
