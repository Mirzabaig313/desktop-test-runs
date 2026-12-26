//! The platform's accent colour for the light and the dark theme ([`SystemAccent`]).

use framebind_render::color::Rgba;

/// The platform's accent colour, one for the light theme and one for the dark, for
/// [`Env::system_accent`](crate::Env::system_accent). A look takes it only when the app asks
/// (`framebind-widgets` turns it into an `Accent`).
///
/// Both colours are opaque wherever a host hands one over:
/// [`App::set_system_accent`](crate::App::set_system_accent) and
/// [`HostValues::with_system_accent`](crate::HostValues::with_system_accent) refuse an accent
/// with either alpha below 255, since a see-through accent breaks the contrast a look
/// checks against what lies under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct SystemAccent {
    /// The accent in the light theme.
    pub light: Rgba,
    /// The accent in the dark theme.
    pub dark: Rgba,
}

impl SystemAccent {
    /// An accent of `light` in the light theme and `dark` in the dark one.
    pub const fn new(light: Rgba, dark: Rgba) -> SystemAccent {
        SystemAccent { light, dark }
    }

    /// `accent` when both its colours are opaque (alpha 255), else `None`: the one check
    /// every place that takes an accent from a host runs.
    pub(crate) fn opaque(accent: Option<SystemAccent>) -> Option<SystemAccent> {
        accent.filter(|a| a.light.3 == u8::MAX && a.dark.3 == u8::MAX)
    }
}
