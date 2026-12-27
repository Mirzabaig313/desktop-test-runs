//! Reading an `App` and its scene in tests: [`AppCounts`] for the counts the app keeps, and
//! [`instances`] for the instance arrays of a scene. It is public so a test in another crate,
//! such as one using `framebind-test`, can pin what a change must not add (rule 11 of
//! `AGENTS.md`) and read colours and positions without depending on `framebind-render`.

use crate::App;

pub use framebind_render::testing::{InstanceData, instances};

#[cfg(test)]
mod tests;

/// A snapshot of the counts an `App` keeps for tests: how often it measured and laid out, and
/// how many elements, layout nodes and reactive nodes are alive.
///
/// Take one before and after the work under test and compare them: the numbers themselves may
/// change between versions, only a difference between two snapshots of one test means
/// something. It is `Copy` and compares with `==`, so taking one inside a loop allocates
/// nothing.
///
/// New counts may be added, so outside this crate a value is made with [`AppCounts::of`] only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AppCounts {
    /// How many times a text was measured since the app was made. A measure count alone misses
    /// relayouts that hit the layout caches: pair it with `layout_passes`.
    pub measure_calls: u64,
    /// How many layout passes ran since the app was made (a frame lays out only when something
    /// changed its layout).
    pub layout_passes: u64,
    /// How many elements are alive now (a virtual list must keep it bounded).
    pub live_elements: usize,
    /// How many layout nodes are alive now (one per element).
    pub layout_nodes: usize,
    /// How many reactive nodes (signals, memos, effects, scopes) are alive now (disposed rows
    /// must free theirs).
    pub live_reactive_nodes: usize,
    /// How many [announcements](crate::announce) wait for the next
    /// [tree build](App::accessibility_tree), which hands them over. It never shows the text.
    /// Always 0 while no accessibility service is active
    /// (see [`App::set_accessibility_active`]).
    pub pending_announcements: usize,
}

impl AppCounts {
    /// The counts of `app` now.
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
