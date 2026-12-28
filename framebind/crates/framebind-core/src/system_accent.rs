//! The platform's accent colour.

use framebind_render::color::Rgba;

/// The platform's accent colour, which [`Env::system_accent`](crate::Env::system_accent) holds. A
/// look uses it only when the app asks for it.
///
/// [`App::set_system_accent`](crate::App::set_system_accent) and
/// [`HostValues::with_system_accent`](crate::HostValues::with_system_accent) refuse a colour that
/// is not opaque, because a look could not check its contrast.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct SystemAccent {
    /// The accent in the light theme.
    pub light: Rgba,
    /// The accent in the dark theme.
    pub dark: Rgba,
}

impl SystemAccent {
    /// The accent for the light and the dark theme.
    pub const fn new(light: Rgba, dark: Rgba) -> SystemAccent {
        SystemAccent { light, dark }
    }

    /// `None` when one of the colours is not opaque.
    pub(crate) fn opaque(accent: Option<SystemAccent>) -> Option<SystemAccent> {
        accent.filter(|a| a.light.3 == u8::MAX && a.dark.3 == u8::MAX)
    }
}
