//! The Glass look for Framebind: the colours, type scale and control sizes of Apple's design
//! language. An app installs [`GLASS`] with [`set_look`](framebind_widgets::set_look).
//!
//! [`GLASS`] makes a theme for each density: the iPhone's values at
//! [`Density::Touch`](framebind_core::Density::Touch), the Mac's at
//! [`Density::Compact`](framebind_core::Density::Compact).
//!
//! # Glass surfaces
//!
//! Bars, floating controls, sheets, the snackbar and the sidebar are glass, of the material in
//! [`Env::glass_material`](framebind_core::Env::glass_material) at the level in
//! [`Env::glass_level`](framebind_core::Env::glass_level). A backend without the glass pass draws
//! their opaque fallback. The system can change them:
//!
//! - With Reduce Transparency the glass has a wide blur and the most tinted tone, at every level.
//! - With Increase Contrast or power saving, or on a platform that does not blur, the surface is
//!   opaque. Increase Contrast adds a 1 dp border.
//! - In an inactive window ([`Env::window_active`](framebind_core::Env::window_active)) the glass
//!   has no lens, rim light or shadow.
//!
//! # Windows without the keyboard
//!
//! In an inactive window, and in one that lost the keyboard to a sheet or a panel
//! ([`Env::window_focused`](framebind_core::Env::window_focused)), controls lose the accent and the
//! focus ring, as in AppKit. The accent stays on text. A custom control follows if it takes its
//! colours from the theme and sets [`Visual::focus_ring`](framebind_core::Visual::focus_ring). Only
//! the native Mac host reports these states.
//!
//! # Accent and contrast
//!
//! [`Look::with_accent`](framebind_widgets::Look::with_accent) sets an app's accent. Labels and
//! marks on it are white or black, whichever [`on_accent`](framebind_widgets::on_accent) picks for
//! 4.5:1. The switch's knob is always white, so on a light accent it can fall below 3:1.
//!
//! Some of Apple's own colour pairs are below 4.5:1, and this look keeps them: secondary text in
//! the light theme, blue and red as text, and white on the red button, on a pressed filled button
//! and on a selected sidebar row.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

use framebind_widgets::Look;

mod blend;
mod model;
mod tokens;

#[cfg(test)]
mod tests;

/// The Glass look, with Apple's blue as its accent.
///
/// ```
/// use framebind_core::{Rgba, View};
/// use framebind_look_glass::GLASS;
/// use framebind_widgets::{Accent, button, set_look};
///
/// /// The app's root: Glass with the app's own accent, in the light and the dark theme.
/// fn app() -> impl View {
///     let accent = Accent::new(Rgba(0, 110, 90, 255), Rgba(80, 210, 180, 255));
///     set_look(GLASS.with_accent(accent));
///     button("Save")
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub const GLASS: Look = Look::new(tokens::glass_theme);
