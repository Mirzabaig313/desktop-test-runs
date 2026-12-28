//! The app's lifecycle state.

/// The app's lifecycle state, which [`Env::lifecycle`](crate::Env::lifecycle) holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Lifecycle {
    /// Shown and taking input. The state at start.
    Active,
    /// Shown without input: a system dialog covers the app, or the system shows the recent apps.
    Inactive,
    /// Not shown.
    Background,
}

impl Lifecycle {
    pub(crate) const fn of(foreground: bool, active: bool) -> Lifecycle {
        match (foreground, active) {
            (false, _) => Lifecycle::Background,
            (true, true) => Lifecycle::Active,
            (true, false) => Lifecycle::Inactive,
        }
    }
}
