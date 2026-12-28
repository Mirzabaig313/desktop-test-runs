//! Checks a desktop window's size and scale before they reach the app. The Apple host uses the same
//! limits.

/// The largest side of a window's drawing surface, in physical px. `MAX_TEXTURE_SIDE_PX` of
/// `framebind-render`'s Metal backend and `FRAMEBIND_MAX_SURFACE_SIDE_PX` in `framebind_host.h`
/// must match.
pub const MAX_SURFACE_SIDE_PX: u32 = 16_384;

/// The smallest display scale: physical px per point on Apple, per dp elsewhere. `DENSITY_RANGE` in
/// `host/mod.rs` and `FRAMEBIND_MIN_DISPLAY_SCALE` in `framebind_host.h` must match.
pub const MIN_DISPLAY_SCALE: f32 = 0.25;

/// The largest display scale. `FRAMEBIND_MAX_DISPLAY_SCALE` in `framebind_host.h` must match.
pub const MAX_DISPLAY_SCALE: f32 = 16.0;

/// A checked size and scale, for `App::set_viewport`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// In physical px, from 1 to [`MAX_SURFACE_SIDE_PX`].
    pub width_px: u32,
    /// In physical px, from 1 to [`MAX_SURFACE_SIDE_PX`].
    pub height_px: u32,
    /// Physical px per dp, from [`MIN_DISPLAY_SCALE`] to [`MAX_DISPLAY_SCALE`].
    pub scale: f32,
}

/// Checks a window's size in physical px and its scale. `None` if one is out of range. The sides
/// are signed, as Win32 and Wayland report them. Pass the result to `App::set_viewport` in one
/// call, so that the tree is laid out once.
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
