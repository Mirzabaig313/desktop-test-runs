//! Core of Framebind, a GPU UI framework: the fine-grained reactive runtime (signals, memos, effects
//! and the scopes that own them), and the element tree built on it, with layout, paint, hit
//! testing and pointer input. A component function runs once; later changes reach only the
//! effects that read the changed signal.
//!
//! Units: layout and styles are logical pixels (dp); paint multiplies by the viewport scale
//! into the physical pixels of the [`Scene`], and pointer events arrive in physical pixels.
//! Text sizes are dp too, also scaled by the user's font scale ([`App::set_font_scale`]).
//!
//! A view is a closure that builds elements and binds them to signals. Most screens need none of
//! their own: `framebind-widgets` has the widgets, and `framebind-test` drives a view in a test.
//!
//! ```
//! use framebind_core::{BuildCx, ElementId, Rgba, TextStyle, View, signal};
//!
//! /// A line of text that counts its taps.
//! fn counter() -> impl View {
//!     let taps = signal(0_u32);
//!     move |cx: &mut BuildCx| -> ElementId {
//!         let line = cx.text(
//!             move || format!("Taps: {}", taps.get()),
//!             || (TextStyle::new(16.0), Rgba(0, 0, 0, 255)),
//!         );
//!         cx.on_tap(line, move || taps.update(|n| *n += 1));
//!         line
//!     }
//! }
//! ```
//!
//! # What is promised
//!
//! This holds for every published crate of Framebind. From 0.1.0 on, a patch version (0.1.1, 0.1.2)
//! breaks no app. A minor version (0.2.0) may, and the changelog says how an app moves to it. The
//! promise covers every public name but these:
//!
//! - **What only Framebind's own crates use.** The item's doc says "outside the version promise" and
//!   links to the statement, or its crate's doc says so for the crate. It may change in any release.
//!   In this crate it is what a host does to the app, most of [`App`]'s methods among it: an app never
//!   holds its `App`, and the methods without that line are the ones a test of an app calls. A host
//!   written by others is not supported.
//! - **New variants of ten enums:** [`PlatformRequest`], [`ImeEdit`], [`InputKind`], [`EnterAction`],
//!   [`Capitalize`], [`MenuAction`], [`AccessibilityChange`], [`FlingAxis`], [`Haptic`] and
//!   [`AutofillHint`]. They are exhaustive, as Framebind's hosts must handle each variant. A new one may
//!   come in any release and is not counted as a break: an app makes these values and has no need to
//!   match on them all. One that matches on some leaves a `_` arm for the rest.
//! - **What is behind the Cargo feature `lab`** of any crate: Framebind's own galleries measure with
//!   it, and an app leaves it off.
//! - **Hidden names,** which start with `__` or are left out of these docs.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]
// Clippy flags every `thread_local!` on Android as "can be made `const`", even one already
// `const { .. }`: the macro expands to the OS-key implementation there and the lint misreads
// it. The host's clippy still runs the lint on the same code.
#![cfg_attr(
    target_os = "android",
    allow(
        clippy::missing_const_for_thread_local,
        reason = "false positive on Android; the host's clippy still checks it"
    )
)]

mod accessibility;
mod activation;
mod animation;
mod announce;
mod app;
mod autofill;
mod canvas;
mod cursor;
mod density;
mod editable;
mod element;
mod fling;
mod focus_handle;
mod gesture;
mod glass_level;
mod glass_material;
mod glass_secrets;
mod host_actions;
mod host_values;
mod icon;
pub mod image;
mod input;
mod lifecycle;
mod locale;
mod paint;
mod path;
pub mod plugin;
pub mod reactive;
mod scroll_input;
mod semantics;
mod style;
mod system_accent;
pub mod testing;
mod text_input;
mod ui_channel;
mod unwind;
mod view;
mod warnings;
mod window_request;
mod window_size;

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

pub use accessibility::EXTRA_ACTION_CLASS;
pub use activation::EnabledValue;
pub use animation::{
    Animated, Easing, SpringConfig, Ticker, Timer, Tween, after, frame_time, spring, ticker, tween,
};
pub use announce::{Urgency, announce};
pub use app::{App, FrameOutput, reveal_focus_again, wipe_sensitive};
pub use autofill::{AutofillField, AutofillHint, AutofillId};
pub use canvas::{
    MAX_PAINTER_IMAGES, MAX_PAINTER_TEXT_CHARS, MAX_PAINTER_TEXTS, MAX_POLYLINE_POINTS, PaintRect,
    Painter,
};
pub use cursor::Cursor;
pub use density::Density;
pub use editable::{EditColors, EditGeometry, Editable};
pub use element::ElementId;
pub use fling::{
    FlingAxis, FlingConfig, FlingCurve, FlingId, FlingSample, FlingState, HostFling,
    MAX_HOST_FLINGS, host_fling,
};
pub use focus_handle::{FocusHandle, FocusTo, move_focus, move_focus_or_else};
pub use gesture::{Axis, DOUBLE_TAP_NS, LONG_PRESS_MS, PanEvent, PanPhase};
pub use glass_level::GlassLevel;
pub use glass_material::GlassMaterial;
pub use glass_secrets::MAX_GLASS_SECRETS;
pub use host_actions::{
    ActionError, Haptic, MAX_SHARE_TEXT_BYTES, MAX_URL_BYTES, URL_SCHEMES, haptic,
    open_app_settings, open_url, share_text,
};
pub use host_values::{
    AppFolders, AppVersion, DeviceInfo, HostValueError, HostValues, MAX_DEVICE_TEXT_BYTES,
    MAX_FOLDER_PATH_BYTES, app_folders, app_version, device_info,
};
pub use input::{BackEdge, BackEvent, PointerButton, PointerEvent, PointerKind, PointerPhase};
pub use lifecycle::Lifecycle;
pub use locale::{Locale, MAX_LOCALE_TAG_BYTES};
pub use path::{FillRule, MAX_PATH_POINTS, MAX_PATH_VERBS, Path};
pub use reactive::{
    FlushReport, Memo, Runtime, Scope, Signal, app_local, create_root_scope, create_scope, effect,
    inherited, memo, on_cleanup, signal, untrack,
};
pub use scroll_input::{AxisScroll, ScrollInput, ScrollInputPhase};
pub use semantics::RangeValue;
pub use semantics::{AccessibilityChange, Adjust, LiveRegion, Role, ScrollStep, Semantics};
pub use style::{
    FOCUS_RING_OFFSET_DP, FOCUS_RING_WIDTH_DP, GLASS_LARGE_DP, GLASS_SMALL_DP, GlassModel,
    GlassOutline, GlassRim, GlassShadow, GlassStyle, MAX_FOCUS_RING_DP, MAX_TRANSFORM_SCALE,
    MIN_TRANSFORM_SCALE, ShadowStyle, Transform, Visual,
};
pub use system_accent::SystemAccent;
pub use text_input::EditFilter;
pub use text_input::FieldKeyRules;
pub use text_input::KeyCode;
pub use text_input::{
    Capitalize, EnterAction, ImeEdit, ImeSelection, ImeText, InputConfig, InputKind, Key, KeyEvent,
    MenuAction, Modifiers, PlatformRequest, SENSITIVE_CLIP_MS, TextInputConfig, clipboard_copy,
    clipboard_cut, clipboard_paste, show_keyboard,
};
pub use ui_channel::{
    MAX_INBOX_VALUES, SPAWN_QUEUE_CAPACITY, SPAWN_THREADS, UI_CHANNEL_CAPACITY, UiSendError,
    UiSender, spawn, ui_channel,
};
pub use view::{BuildCx, Env, Image, ImageFit, ImageState, View, provide};
pub use warnings::{Warning, warn};
pub use window_request::{
    ButtonLayout, MAX_SIDE_BUTTONS, MAX_WINDOW_REQUESTS, ResizeEdge, WindowButton, WindowFrame,
    WindowRequest,
};
pub use window_size::{
    MIN_EXPANDED_WIDTH_DP, MIN_EXTRA_LARGE_WIDTH_DP, MIN_LARGE_WIDTH_DP, MIN_MEDIUM_WIDTH_DP,
    WidthClass, WindowSize,
};

/// The layout box of a node.
pub use framebind_layout::LayoutFrame;
/// What a widget crate needs to fill a [`LayoutStyle`].
pub use framebind_layout::{
    Align, Dimension, Direction, Edges, FlexWrap, Justify, LayoutStyle, MAX_DP, Offsets, Position,
};
pub use framebind_render::color::Rgba;
pub use framebind_render::cost::{ClassCost, FrameCost, GlassCost};
pub use framebind_render::renderer_config::{
    BackendPreference, RendererConfig, RendererStage, StageChoice,
};
pub use framebind_render::report::FrameReport;
/// What a frame draws. An app only passes it on; its methods are
/// [outside the version promise](crate#what-is-promised).
pub use framebind_render::scene::Scene;
/// The painter an [`App`] is made with, by a host or a test; it is
/// [outside the version promise](crate#what-is-promised).
pub use framebind_text::TextPainter;
/// The editing model an [`Editable`] shows, for widget crates that only depend on this one.
pub use framebind_text::{CaretMotion, DEFAULT_MAX_LEN_BYTES, EditBuffer};
pub use framebind_text::{IconData, IconProblem, TextStyle};
/// Whether secret buffers are kept in RAM, for apps that show it (`framebind-text` holds the
/// port a host installs).
pub use framebind_text::{LockedMemory, locked_memory};
