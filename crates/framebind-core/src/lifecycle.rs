//! Where the app stands in its lifecycle: shown and taking input, shown without input, or not
//! shown ([`Lifecycle`]).

/// Where the app stands in its lifecycle, for [`Env::lifecycle`](crate::Env::lifecycle). The
/// host tells the app with [`App::set_foreground`](crate::App::set_foreground) and
/// [`App::set_active`](crate::App::set_active); the state is `Background` while the app is not
/// in the foreground, else `Active` or `Inactive` by the last `set_active`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Lifecycle {
    /// Shown and taking input. The start value.
    Active,
    /// Shown and not taking input: a system dialog covers the app, or the system shows its
    /// list of recent apps.
    Inactive,
    /// Not shown.
    Background,
}

impl Lifecycle {
    /// The state of an app in the foreground or not, and active or not: not in the foreground
    /// is `Background`, whatever `active` says.
    pub(crate) const fn of(foreground: bool, active: bool) -> Lifecycle {
        match (foreground, active) {
            (false, _) => Lifecycle::Background,
            (true, true) => Lifecycle::Active,
            (true, false) => Lifecycle::Inactive,
        }
    }
}
