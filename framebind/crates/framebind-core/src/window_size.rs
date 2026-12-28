//! The window's size and its width class.

/// The narrowest [`WidthClass::Medium`] window, in dp. The edges are those of Material 3's window
/// size classes.
pub const MIN_MEDIUM_WIDTH_DP: f32 = 600.0;

/// The narrowest [`WidthClass::Expanded`] window, in dp.
pub const MIN_EXPANDED_WIDTH_DP: f32 = 840.0;

/// The narrowest [`WidthClass::Large`] window, in dp.
pub const MIN_LARGE_WIDTH_DP: f32 = 1200.0;

/// The narrowest [`WidthClass::ExtraLarge`] window, in dp.
pub const MIN_EXTRA_LARGE_WIDTH_DP: f32 = 1600.0;

/// The window's size in dp, as [`Env::window_size`](crate::Env::window_size) holds it. Moving the
/// window to a display of another density changes it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct WindowSize {
    /// Width in dp.
    pub width: f32,
    /// Height in dp.
    pub height: f32,
}

impl WindowSize {
    /// A window of `width` by `height` dp.
    pub const fn new(width: f32, height: f32) -> WindowSize {
        WindowSize { width, height }
    }

    /// The window's width class. A width of NaN is [`WidthClass::Compact`].
    pub fn width_class(&self) -> WidthClass {
        let w = self.width;
        if w >= MIN_EXTRA_LARGE_WIDTH_DP {
            WidthClass::ExtraLarge
        } else if w >= MIN_LARGE_WIDTH_DP {
            WidthClass::Large
        } else if w >= MIN_EXPANDED_WIDTH_DP {
            WidthClass::Expanded
        } else if w >= MIN_MEDIUM_WIDTH_DP {
            WidthClass::Medium
        } else {
            WidthClass::Compact
        }
    }
}

/// A window's width class ([`WindowSize::width_class`]), ordered from narrow to wide. A layout that
/// depends on the class and not on the width stays the same while the window is resized within one
/// class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum WidthClass {
    /// Under 600 dp: a phone held upright.
    Compact,
    /// 600 dp up to 840 dp: a tablet held upright, an unfolded phone.
    Medium,
    /// 840 dp up to 1,200 dp: a tablet on its side.
    Expanded,
    /// 1,200 dp up to 1,600 dp: a large tablet.
    Large,
    /// 1,600 dp and wider: a desktop window.
    ExtraLarge,
}
