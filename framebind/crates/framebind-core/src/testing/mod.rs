//! Helpers for tests: [`AppCounts`] for an app's counters and [`instances`] for what a scene draws.

use crate::App;

pub use framebind_render::testing::{InstanceData, instances};

#[cfg(test)]
mod tests;

/// A snapshot of an `App`'s counters. Take one before and one after the work under test and compare
/// them. The numbers themselves can change between versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AppCounts {
    /// Text measurements since the app was made. A relayout that hits the layout caches does not
    /// count here, so check `layout_passes` too.
    pub measure_calls: u64,
    /// Layout passes since the app was made.
    pub layout_passes: u64,
    /// Live elements.
    pub live_elements: usize,
    /// Live layout nodes, one per element.
    pub layout_nodes: usize,
    /// Live signals, memos, effects and scopes.
    pub live_reactive_nodes: usize,
    /// [Announcements](crate::announce) that wait for the next [accessibility
    /// tree](App::accessibility_tree). Always 0 while no accessibility service is active (see
    /// [`App::set_accessibility_active`]).
    pub pending_announcements: usize,
}

impl AppCounts {
    /// The current counts of `app`.
    pub fn of(app: &App) -> AppCounts {
        AppCounts {
            measure_calls: app.measure_calls(),
            layout_passes: app.layout_passes(),
            live_elements: app.live_elements(),
            layout_nodes: app.layout_nodes(),
            live_reactive_nodes: app.live_reactive_nodes(),
            pending_announcements: app.pending_announcements(),
        }
    }
}
