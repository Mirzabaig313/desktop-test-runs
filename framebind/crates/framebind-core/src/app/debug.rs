//! `Debug` of the app and of a frame, without what is on the screen.

use std::fmt;

use super::{App, FrameOutput};

/// All but the scene, whose glyphs tell what is on the screen.
impl fmt::Debug for FrameOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FrameOutput")
            .field("clear", &self.clear)
            .field("wants_next", &self.wants_next)
            .field("effects_capped", &self.effects_capped)
            .finish_non_exhaustive()
    }
}

/// The viewport alone: the rest holds the app's texts and its state.
impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("App")
            .field("viewport", &self.viewport)
            .finish_non_exhaustive()
    }
}
