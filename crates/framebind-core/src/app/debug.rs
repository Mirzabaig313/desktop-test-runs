//! `Debug` of the app and of a frame, without anything that is on the screen.

use std::fmt;

use super::{App, FrameOutput};

impl fmt::Debug for FrameOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FrameOutput")
            .field("clear", &self.clear)
            .field("wants_next", &self.wants_next)
            .field("effects_capped", &self.effects_capped)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("App")
            .field("viewport", &self.viewport)
            .finish_non_exhaustive()
    }
}
