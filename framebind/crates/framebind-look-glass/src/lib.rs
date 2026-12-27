//! The Glass look: the colours, type scale and control sizes of Apple's design language, as a
//! package. An app installs [`GLASS`] with [`set_look`](framebind_widgets::set_look), or
//! gives it to a root that does, as the gallery's `gallery_with_looks` does.
//!
//! [`GLASS`] makes a theme for each of the two densities. At
//! [`Density::Touch`](framebind_core::Density::Touch) it takes the iPhone's values, at
//! [`Density::Compact`](framebind_core::Density::Compact) the Mac's. Where Apple gives no
//! number, the comment in `tokens.rs` says where a value comes from: measured on a Mac Catalyst
//! window, the Human Interface Guidelines, or still to verify on a device.
//!
//! What a widget draws from the theme: its colours and type styles, the control sizes and
//! the button shape, the bar, floating and sheet materials, the levels (a card's group radius
//! with no line and no shadow; a menu's, a snackbar's and a dialog's radius and shadow), the
//! tonal button's `Fill`, and a text field's border. The switch is a track at both densities:
//! the iPhone's at `Touch` and the Mac's mini switch of a grouped form at `Compact`. A menu, a snackbar, a dialog and the field border take Apple's values measured on the
//! Mac (macOS 27.3) and used for the iPhone until it is measured there. Not built: Apple's
//! 0.5 dp outer line and 1 dp top and bottom highlights on menus and alerts (a glass pass
//! detail), the field's own radius (about 7; the field reads the medium radius, 12) and its
//! fill (white, and 23, 23, 24 in dark; the field fills with `Surface`).
//!
//! Bars, floating controls, sheets, the snackbar and the sidebar carry glass tokens: the model fitted
//! to Apple's glass on macOS 27.3 at the slider's five anchors and two size classes
//! (`model/mod.rs`), which the widgets mix at the app's
//! [`Env::glass_level`](framebind_core::Env::glass_level), of the material the app picks
//! ([`Env::glass_material`](framebind_core::Env::glass_material): Regular, Clear or Blur). The
//! widgets ask the renderer for glass on those surfaces; a backend without the glass pass draws
//! each as its fallback fill. The `Blur` material is Regular's model with no lens and no rim
//! light. With Reduce Transparency the glass is Regular's most tinted anchor with a wide blur and no
//! sharp read, at every level; with Increase Contrast or power saving, or where the platform blurs
//! nothing, the tokens are opaque
//! and the surface is a plain fill, and Increase Contrast also gives it a 1 dp border. In a window that
//! is not the active one ([`Env::window_active`](framebind_core::Env::window_active)) the glass is
//! macOS's own there: one blur under a tone, with no lens, no rim light and no shadow of its own.
//! There, and behind a sheet or a panel that took the keyboard
//! ([`Env::window_focused`](framebind_core::Env::window_focused)), where the glass stays as it is, its
//! controls have no accent, an app's neither, as AppKit's: a filled and a danger button look like any
//! other, selected rows and chips, switches, boxes, sliders, progress bars and a text selection are
//! grey, a sidebar's icons are dimmer and no focus ring is drawn. The accent as text or as an icon
//! stays. They change in one frame, with no animation. A control of the app's own that takes its
//! colours from the theme follows with no code; one that sets no [`Visual::focus_ring`](framebind_core::Visual::focus_ring)
//! keeps the core's black or white ring. Only the native Mac's host reports such a window.
//!
//! An app's accent goes through [`Look::with_accent`](framebind_widgets::Look::with_accent): it
//! replaces `Primary` and `PrimaryFill`, and the focus ring, the pressed fill and a sidebar's
//! selected row follow it; the label on the filled button, a chosen chip and a selected sidebar
//! row is [`on_accent`](framebind_widgets::on_accent) of it, white or black, and so are the
//! checkbox's check and the radio's dot (their styles' mark role is `OnPrimary`). The switch's knob
//! stays white on any accent, as Apple's is on every tint, set apart from the track by its
//! shadow: on a light accent it reads below 3:1, as on iOS. The pressed fill under an accent is
//! [`pressed_accent`](framebind_widgets::pressed_accent) of it, so the pressed label keeps 4.5:1.
//! The light secondary text, the blue and the red as text, and white on a
//! pressed filled button and on a selected sidebar row are below 4.5:1, as Apple's own colours are; the tests list each such pair with its measured
//! ratio.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

use framebind_widgets::Look;

mod blend;
mod model;
mod tokens;

#[cfg(test)]
mod tests;

/// The Glass look.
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
