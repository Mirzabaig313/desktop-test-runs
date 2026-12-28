//! What an app hides while its screen is recorded, mirrored or shared.

/// What an app hides while its screen is recorded, mirrored or shared. The app chooses the start
/// value with `AppConfig::hide_in_capture` and changes it with
/// [`Env::hide_in_capture`](crate::Env::hide_in_capture).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CaptureHiding {
    /// The secrets: a secret field stays masked and cannot be revealed, and a solid shape covers
    /// sensitive text and what the app marked with
    /// [`BuildCx::mark_secret`](crate::BuildCx::mark_secret). Everything else shows, and the app
    /// can be used.
    #[default]
    Secrets,
    /// The whole app, under the iPhone's privacy cover. Where the shell has no cover (Mac Catalyst,
    /// an iPhone app on a Mac) only the secrets are hidden.
    App,
    /// Nothing. The app can still read [`Env::screen_captured`](crate::Env::screen_captured).
    ///
    /// A capture that hides something goes on hiding the secrets until it ends, also when the app
    /// chooses this while it runs, and also when the app is closed and opened again. So one that
    /// runs before the app's first frame hides them, unless this is the start value of
    /// `AppConfig::hide_in_capture`.
    Nothing,
}
