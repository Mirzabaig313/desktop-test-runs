//! The window's size in dp, as the host reports it, and its width class.

/// The narrowest window, in dp, that is [`WidthClass::Medium`]: Material 3's edge between the
/// compact and medium window size classes.
pub const MIN_MEDIUM_WIDTH_DP: f32 = 600.0;

/// The narrowest window, in dp, that is [`WidthClass::Expanded`] (Material 3's edge).
pub const MIN_EXPANDED_WIDTH_DP: f32 = 840.0;

/// The narrowest window, in dp, that is [`WidthClass::Large`] (Material 3's edge).
pub const MIN_LARGE_WIDTH_DP: f32 = 1200.0;

/// The narrowest window, in dp, that is [`WidthClass::ExtraLarge`] (Material 3's edge).
pub const MIN_EXTRA_LARGE_WIDTH_DP: f32 = 1600.0;

/// The window's size in dp: what [`Env::window_size`](crate::Env::window_size) holds. It is the
/// viewport in physical px divided by the display scale, so a window that moves to a display of
/// another density changes it without changing its px.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct WindowSize {
    /// Width in dp.
    pub width: f32,
    /// Height in dp.
    pub height: f32,
}

impl WindowSize {
    /// A window `width` by `height` dp.
    pub const fn new(width: f32, height: f32) -> WindowSize {
        WindowSize { width, height }
    }

    /// The window's width class, by Material 3's window size classes: each class starts at its
    /// `MIN_*_WIDTH_DP` edge, inclusive. A width that is NaN or under [`MIN_MEDIUM_WIDTH_DP`]
    /// is [`WidthClass::Compact`].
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

/// A window's width class ([`WindowSize::width_class`]): a layout picks its form by class, so
/// a resize within one class leaves the form as it is. The classes are ordered from narrow to
/// wide, so `class >= WidthClass::Expanded` reads "expanded or wider".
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
