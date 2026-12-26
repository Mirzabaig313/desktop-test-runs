//! The checked step from a window's size and scale, as a desktop OS reports them, to
//! `App::set_viewport`. A desktop host passes every resize and scale change through
//! [`viewport_from_window`], so a bad value is refused in one place before it reaches the app
//! (guideline 38). The Apple host checks a layer's size and its display scale against the same
//! three bounds, which `framebind-apple` re-exports under the same names.

/// The largest side of a window's drawing surface, in physical pixels. A side of 0 or above it
/// is refused by [`viewport_from_window`] and by the Apple host's `framebind_host_attach_layer`
/// and `framebind_host_resize`. The Metal backend refuses the same sizes on its own, with the
/// same number (`MAX_TEXTURE_SIDE_PX` in `framebind-render`'s `metal/mod.rs`); the checks here
/// keep a bad size from reaching the host's viewport. `FRAMEBIND_MAX_SURFACE_SIDE_PX` in
/// `framebind_host.h` is this number.
pub const MAX_SURFACE_SIDE_PX: u32 = 16_384;

/// The smallest display scale a host takes: physical pixels per point on Apple, per dp on the
/// desktops. The range is the one this crate takes for a density (`DENSITY_RANGE` in
/// `host/mod.rs`); a scale outside it, or not a number, is refused by [`viewport_from_window`]
/// and refuses the whole of Apple's `framebind_host_config` call.
/// `FRAMEBIND_MIN_DISPLAY_SCALE` in `framebind_host.h` is this number.
pub const MIN_DISPLAY_SCALE: f32 = 0.25;

/// The largest display scale a host takes (see [`MIN_DISPLAY_SCALE`]).
/// `FRAMEBIND_MAX_DISPLAY_SCALE` in `framebind_host.h` is this number.
pub const MAX_DISPLAY_SCALE: f32 = 16.0;

/// A window's size and scale after [`viewport_from_window`] checked them: the three arguments
/// of `App::set_viewport`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// The width in physical pixels, from 1 to [`MAX_SURFACE_SIDE_PX`].
    pub width_px: u32,
    /// The height in physical pixels, from 1 to [`MAX_SURFACE_SIDE_PX`].
    pub height_px: u32,
    /// Physical pixels per dp, from [`MIN_DISPLAY_SCALE`] to [`MAX_DISPLAY_SCALE`].
    pub scale: f32,
}

/// The viewport of a window `width_px` by `height_px` physical pixels at `scale` physical
/// pixels per dp, or `None` for a side of 0, below 0 or above [`MAX_SURFACE_SIDE_PX`], or a
/// scale that is not finite or lies outside [`MIN_DISPLAY_SCALE`] to [`MAX_DISPLAY_SCALE`]. The
/// sides are `i32`, the type Win32's client rectangle and Wayland's configure event carry, so a
/// negative side is refused here and not by each host. The host passes the whole viewport to
/// `App::set_viewport` in one call, so a resize and a scale change lay the tree out once.
pub fn viewport_from_window(width_px: i32, height_px: i32, scale: f32) -> Option<Viewport> {
    let side = |px: i32| {
        u32::try_from(px)
            .ok()
            .filter(|px| (1..=MAX_SURFACE_SIDE_PX).contains(px))
    };
    let scale = (scale.is_finite() && (MIN_DISPLAY_SCALE..=MAX_DISPLAY_SCALE).contains(&scale))
        .then_some(scale)?;
    Some(Viewport {
        width_px: side(width_px)?,
        height_px: side(height_px)?,
        scale,
    })
}
