//! Building the element tree: [`View`] and the [`BuildCx`] it builds with.

mod adjust;
mod dispose_on_unwind;
mod image;
mod keyed_rows;
mod keys;
mod merge;
mod provide;
mod secondary_click;
mod window_requests;

use std::cell::RefCell;
use std::fmt;
use std::hash::Hash;
use std::rc::{Rc, Weak};

use framebind_layout::{Edges, LayoutFrame, LayoutStyle};
use framebind_render::color::Rgba;
use framebind_render::report::FrameReport;
use framebind_text::{IconData, TextStyle};

use crate::accessibility;
use crate::canvas::{Canvas, Painter};
use crate::cursor::Cursor;
use crate::density::Density;
use crate::element::{
    ActivateHandler, BackHandler, DownCall, DownHandler, Element, ElementId, HoverHandler,
    LongPressHandler, PanHandler, PointHandler, PressHandler, RevealBelow, RevealHandler,
    ScrollInputHandler, ScrollPageHandler, ShortcutSlot, TapHandler, TextContent, Tree,
};
use crate::fling::FlingConfig;
use crate::gesture::{Axis, PanEvent};
use crate::glass_level::GlassLevel;
use crate::glass_material::GlassMaterial;
use crate::input::BackEvent;
use crate::lifecycle::Lifecycle;
use crate::locale::Locale;
#[cfg(debug_assertions)]
use crate::reactive::reads_below;
use crate::reactive::{
    CallScopes, Scope, Signal, create_scope, effect, on_cleanup, owner_disposed, signal, tracker,
};
use crate::scroll_input::AxisScroll;
use crate::semantics::{A11yAction, ScrollStep, Semantics};
use crate::style::{Transform, Visual};
use crate::system_accent::SystemAccent;
use crate::text_input::{Key, Modifiers};
use crate::window_request::WindowFrame;
use crate::window_size::WindowSize;
pub use image::{Image, ImageFit, ImageState};
pub(crate) use image::{ImageContent, fit_picture};
use keyed_rows::KeyedRows;

pub use provide::provide;

/// Something that builds a part of the element tree, once (a component function runs once;
/// later changes reach only the bindings that read the changed signal).
///
/// A `Box<dyn View>` is a view too, for code that picks a view at run time (a navigator's
/// screens).
///
/// ```
/// use framebind_core::{BuildCx, Dimension, ElementId, LayoutStyle, Rgba, View, Visual};
///
/// /// A square of `side` dp in `color`.
/// fn swatch(side: f32, color: Rgba) -> impl View {
///     move |cx: &mut BuildCx| -> ElementId {
///         let square = cx.element();
///         cx.bind_layout(square, move || LayoutStyle {
///             width: Dimension::Dp(side),
///             height: Dimension::Dp(side),
///             ..LayoutStyle::default()
///         });
///         cx.bind_visual(square, move || Visual::default().background(color));
///         square
///     }
/// }
/// ```
pub trait View: BoxedView {
    /// Builds this part of the tree and returns its root element. Runs once: what changes
    /// later goes through the bindings it sets up.
    fn build(self, cx: &mut BuildCx) -> ElementId;
}

/// The sealed half of [`View`]: public inside this private module, so the trait can be
/// `View`'s supertrait, while no other crate can name it, and so none can implement it.
///
/// The two examples guard that seal against a later change: each is an outside crate's
/// implementation, and each must fail with its own error. The first fails with E0405 (no
/// trait `BoxedView` at the crate root), so a re-export there makes it compile and the
/// doctest fail. The second fails with E0603 (the module `view` is private), so making
/// `view` and this module public does the same.
///
/// ```compile_fail,E0405
/// use framebind_core::{BuildCx, ElementId};
///
/// struct Mine;
///
/// impl framebind_core::BoxedView for Mine {
///     fn build_boxed(self: Box<Self>, cx: &mut BuildCx) -> ElementId {
///         cx.element()
///     }
/// }
/// ```
///
/// ```compile_fail,E0603
/// use framebind_core::{BuildCx, ElementId};
///
/// struct Mine;
///
/// impl framebind_core::view::sealed::BoxedView for Mine {
///     fn build_boxed(self: Box<Self>, cx: &mut BuildCx) -> ElementId {
///         cx.element()
///     }
/// }
/// ```
mod sealed {
    use super::{BuildCx, ElementId, View};

    /// What lets a `Box<dyn View>` build: `build` takes the view by value, which a trait
    /// object cannot do, so the box hands itself over instead. Every [`View`] has it.
    pub trait BoxedView {
        fn build_boxed(self: Box<Self>, cx: &mut BuildCx) -> ElementId;
    }

    impl<V: View> BoxedView for V {
        fn build_boxed(self: Box<Self>, cx: &mut BuildCx) -> ElementId {
            (*self).build(cx)
        }
    }
}

use sealed::BoxedView;

impl View for Box<dyn View> {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        self.build_boxed(cx)
    }
}

/// Any `FnOnce(&mut BuildCx) -> ElementId` is a view.
impl<F: FnOnce(&mut BuildCx) -> ElementId> View for F {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        self(cx)
    }
}

/// Values the platform sets through the [`App`](crate::App). Read them inside a binding to
/// follow changes. More values may come, so it is only built by the app.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Env {
    /// Dark theme: what widgets paint with. Once [`Env::dark_override`] or
    /// [`Env::system_dark`] has left its start value (`None`, false), it is always
    /// `dark_override.unwrap_or(system_dark)`. Setting a start value (the system light, or no
    /// override) does not count. Hosts set the theme with
    /// [`App::set_system_dark`](crate::App::set_system_dark) and apps with `dark_override`.
    ///
    /// A direct write of `dark` (in [`App::update`](crate::App::update) or a handler) stands
    /// before that, and repaints what binds `dark`, but not the default clear colour, which
    /// follows it at the next repaint. After that, the flush undoes the write; the undone
    /// write still asks for one frame.
    pub dark: Signal<bool>,
    /// The platform's dark setting, false at start. Set with
    /// [`App::set_system_dark`](crate::App::set_system_dark).
    pub system_dark: Signal<bool>,
    /// The app's own theme choice, `None` (follow the system) at start. The app writes it, for
    /// example from a theme switch; [`Env::dark`] follows it.
    pub dark_override: Signal<Option<bool>>,
    /// Space the system bars (and the keyboard) cover on each side, in dp, [`Edges::ZERO`] at
    /// start: the app keeps its content inside. Set with
    /// [`App::set_safe_area`](crate::App::set_safe_area); every side is finite and not
    /// negative.
    pub safe_area: Signal<Edges>,
    /// The height the soft keyboard covers at the window's bottom edge, in dp, 0 at start: 0
    /// while no soft keyboard is shown, and on a host that knows of none. It is measured from
    /// the window's bottom edge, so it includes what lies under the keyboard there (a
    /// navigation bar). [`Env::safe_area`] includes the keyboard too; this value tells the
    /// keyboard from the system bars, for an app that changes its layout while the keyboard is
    /// up (a bottom bar that hides). A hardware keyboard and a field focused with the keyboard
    /// closed leave it at 0. Set by the host with
    /// [`App::set_keyboard_inset`](crate::App::set_keyboard_inset); it is finite and not
    /// negative.
    pub keyboard_inset: Signal<f32>,
    /// Whether emoji draw in colour: `None` until the platform has drawn one, then false when
    /// an emoji had neither a colour nor an outline and was left blank. Set with
    /// [`App::set_color_emoji`](crate::App::set_color_emoji).
    pub color_emoji: Signal<Option<bool>>,
    /// Whether the app should use less, false at start: true when the system asks apps to
    /// save power (battery saver) or the device is of a low-memory class. Widgets then animate
    /// at a lower rate, or not at all, and never change what they show or mean. Set with
    /// [`App::set_power_saving`](crate::App::set_power_saving).
    pub power_saving: Signal<bool>,
    /// Whether animations are reduced, false at start: what widgets follow. Once
    /// [`Env::reduce_motion_override`] or [`Env::system_reduce_motion`] has left its start
    /// value (`None`, false), it is always `reduce_motion_override.unwrap_or(system_reduce_motion)`,
    /// kept as [`Env::dark`] is (a direct write before that stands, and after it is undone).
    /// The dialog, the segmented control and the navigator read it, and a widget that reads it
    /// never changes what it shows or means. Read it untracked where an animation starts. Hosts set the
    /// system value with [`App::set_reduce_motion`](crate::App::set_reduce_motion) and apps
    /// the override.
    pub reduce_motion: Signal<bool>,
    /// The platform's reduce-motion setting, false at start: true when its "remove animations"
    /// setting is on (on Android, an animator duration scale of 0). Set with
    /// [`App::set_reduce_motion`](crate::App::set_reduce_motion).
    pub system_reduce_motion: Signal<bool>,
    /// The app's own reduce-motion choice, `None` (follow the system) at start. The app writes
    /// it, for example from a settings switch; [`Env::reduce_motion`] follows it.
    pub reduce_motion_override: Signal<Option<bool>>,
    /// How tinted glass is drawn, [`GlassLevel::DEFAULT`] at start, for a look to read.
    /// It is always `glass_level_override.unwrap_or(GlassLevel::DEFAULT)`; a direct write is
    /// undone at the next flush, and an override equal to the level writes nothing and asks
    /// for no frame. No host sets a system value for it.
    pub glass_level: Signal<GlassLevel>,
    /// The app's own glass level, `None` (the default level) at start. The app writes it, for
    /// example from a settings slider through [`GlassLevel::from_fraction`];
    /// [`Env::glass_level`] follows it. Write it only when it changes: an equal write asks for
    /// no frame, but reruns the effect that keeps the level (no heap operation).
    pub glass_level_override: Signal<Option<GlassLevel>>,
    /// The glass the app chose for its look's see-through surfaces, [`GlassMaterial::Regular`] at
    /// start, for a look to read. The app writes it, for example from a settings control; no host
    /// does.
    pub glass_material: Signal<GlassMaterial>,
    /// Whether the user asked the system to make translucent surfaces opaque, false at start.
    /// A look then draws every see-through surface as a solid one. Set with
    /// [`App::set_reduce_transparency`](crate::App::set_reduce_transparency).
    pub reduce_transparency: Signal<bool>,
    /// Whether the user asked the system for stronger contrast, false at start. A look then
    /// uses stronger borders and text colours. Set with
    /// [`App::set_increase_contrast`](crate::App::set_increase_contrast).
    pub increase_contrast: Signal<bool>,
    /// Whether the app's window is the one the user works in, true at start. False while another
    /// window or another app is in front, on a desktop system that draws its inactive windows apart
    /// from the active one; a look that follows such a system then draws its glass without the lens
    /// and the light. A sheet or a panel over the window leaves it true
    /// ([`Env::window_focused`]). It says nothing of the app's lifecycle ([`Env::lifecycle`]): an inactive window is
    /// shown, and its app may be the active one. A host whose system draws no such difference never
    /// sets it. Set with [`App::set_window_active`](crate::App::set_window_active).
    pub window_active: Signal<bool>,
    /// The app's window as a desktop host that leaves its frame to the app tells it:
    /// [`WindowFrame::default`] at start, where the app draws no frame, and never changed by a
    /// phone host. A header bar shows while [`WindowFrame::app_draws_frame`] is true and fills the
    /// top of [`Env::safe_area`]. Set with [`App::set_window_frame`](crate::App::set_window_frame).
    pub window_frame: Signal<WindowFrame>,
    /// Whether the app's window has the keyboard, true at start: on a Mac, whether it is the key
    /// window. A window can lose it and stay [active](Env::window_active), behind a sheet or a panel
    /// (About). A look that follows such a system then draws its controls without the accent and
    /// keeps its glass, and a text field hides its caret. A window that is not active has no keyboard
    /// either, whatever this says, so a reader asks for both. A host whose system draws no such
    /// difference never sets it. Set with
    /// [`App::set_window_focused`](crate::App::set_window_focused).
    pub window_focused: Signal<bool>,
    /// Whether the platform blurs what lies behind a surface on this device now, true at start. False
    /// where a host says that it does not; a look then draws opaque surfaces in place of its glass.
    /// No host of the framework sets it. The framework's glass blurs in the app's own frame and does
    /// not use the system's blur, so Android's switch for that
    /// (`WindowManager.isCrossWindowBlurEnabled`) says nothing of it: phone makers turn the switch
    /// off on phones that can draw this glass. A battery saver is [`Env::power_saving`]. Set with
    /// [`App::set_backdrop_blur_available`](crate::App::set_backdrop_blur_available).
    pub backdrop_blur_available: Signal<bool>,
    /// Whether the platform's clipboard takes the copy of a shown secret, true at start. Where it
    /// does not (a Mac, whose clipboard other apps can keep; GNOME on Linux, which keeps a copy of
    /// its own), the host drops such a copy, and a widget offers none. Set with
    /// [`App::set_secret_copies`](crate::App::set_secret_copies).
    pub secret_copies: Signal<bool>,
    /// Whether the system says that the app's screen is recorded, mirrored or shared, false at start.
    /// The iPhone's host sets it, whatever the app chose to hide. It can be late or wrong: the system
    /// tells of a capture once it runs, and misses some; a screenshot is never told of beforehand.
    /// Set with [`App::set_screen_captured`](crate::App::set_screen_captured).
    pub screen_captured: Signal<bool>,
    /// Whether secrets are not drawn now, false at start: the screen is captured and the app did not
    /// choose to hide nothing. What is marked ([`BuildCx::mark_secret`]) and sensitive text are then a
    /// solid shape; a widget that reveals a secret masks it and refuses to reveal it, and an app can
    /// say why in its own words. A marked thing shows again when the capture ends; an app that shows it
    /// on demand closes it when this turns true. Set with
    /// [`App::set_secrets_hidden`](crate::App::set_secrets_hidden).
    pub secrets_hidden: Signal<bool>,
    /// Whether a text field shows a round handle under its caret after a tap, as Android does, true
    /// at start. The host of a platform that shows none for a plain caret (an iPhone, a Mac) sets it
    /// false; the two handles of a finger's selection show either way. Set with
    /// [`App::set_caret_handle`](crate::App::set_caret_handle).
    pub caret_handle: Signal<bool>,
    /// How close together a look sets its controls, [`Density::Touch`] at start. Set with
    /// [`App::set_density`](crate::App::set_density).
    pub density: Signal<Density>,
    /// How a scroll view's fling moves, [`FlingConfig::default`] at start (the in-framework
    /// spline, 20 and 8,000 dp/s). A scroll view and a swipe row read it at each release (the
    /// swipe only for its `max_speed` cap). Set by the host with
    /// [`App::set_fling_config`](crate::App::set_fling_config), which keeps its limits finite,
    /// above 0 and in order; a direct write of the signal is not checked, so a reader takes the
    /// limits through [`FlingConfig::checked`].
    pub fling: Signal<FlingConfig>,
    /// The platform's frame statistics line, empty until the first one. Set with
    /// [`App::set_frame_stats`](crate::App::set_frame_stats), and only while
    /// [`Env::show_frame_stats`] is true.
    pub frame_stats: Signal<String>,
    /// The latest frame report: the times and a scene's cost as numbers, `None` until the
    /// platform has one. A platform has one only when the app asked for it
    /// (`RendererConfig::with_frame_report`) and its renderer can make it. Set with
    /// [`App::set_frame_report`](crate::App::set_frame_report), at most once a second and only
    /// on a frame drawn anyway, and only while [`Env::show_frame_stats`] is true.
    ///
    /// The numbers are the latest each thread has, not one frame's: `ui_ns` is the frame
    /// before the one being built, `render_ns` the last submitted frame, `gpu_ns` the frame
    /// drawn two draws before the latest, and the cost is of the renderer's kept scene, which
    /// is a scene that was never drawn when its frame was skipped.
    pub frame_report: Signal<Option<FrameReport>>,
    /// Whether the app shows [`Env::frame_stats`] and [`Env::frame_report`], false at start. An
    /// app that shows them (a debug overlay) sets it true; until then the platform formats no
    /// line and writes no report. The platform reads it with
    /// [`App::shows_frame_stats`](crate::App::shows_frame_stats).
    pub show_frame_stats: Signal<bool>,
    /// Physical px per dp (the display density), 1 at start. Set with
    /// [`App::set_viewport`](crate::App::set_viewport), which holds it to 0.25..=16 (0, negative
    /// and non-finite scales become 1).
    pub scale: Signal<f32>,
    /// The window's size in dp, [`WindowSize::default`] (0 by 0) at start: the viewport divided
    /// by [`Env::scale`]. Set with [`App::set_viewport`](crate::App::set_viewport), which writes
    /// it only when it changes (an equal viewport and scale write nothing). `App::new` builds
    /// the root before any host call, so the first build reads 0 by 0; a view that picks a
    /// form by the width builds its narrow form first.
    pub window_size: Signal<WindowSize>,
    /// The user's text size setting from the platform, 0.5..=3, 1 by default. Text is laid out
    /// and painted at its dp size × this; the app applies it, so widgets read it only to adapt
    /// other things to large text. Set with [`App::set_font_scale`](crate::App::set_font_scale).
    pub font_scale: Signal<f32>,
    /// The focused element, of any kind, `None` by default. A text field sets it to its own
    /// element (one with a [`text_input`](BuildCx::text_input)) in its tap handler, and clears
    /// it to give the focus up; other elements (a button that keyboard navigation or an
    /// accessibility service moved to) may hold it too. It stays set while the element exists
    /// and is attached to the root, and goes back to `None` after a flush that leaves the
    /// element removed or detached (an element detached and attached again within one flush
    /// keeps it). Attaching the element again does not give it the focus back.
    ///
    /// The keyboard follows from it: only a focused element with a text input takes the
    /// keyboard. After every flush the app starts input when such an element becomes focused,
    /// and hides the keyboard when the focus moves to `None` or to an element without a text
    /// input; the field it left finishes its composition either way.
    pub focus: Signal<Option<ElementId>>,
    /// The app is in the foreground (its window is shown), true at start. The platform sets it
    /// with [`App::set_foreground`](crate::App::set_foreground) when the app goes to the
    /// background and comes back, so widgets can hide what should not stay on screen there.
    pub foreground: Signal<bool>,
    /// Where the app stands in its lifecycle, [`Lifecycle::Active`] at start, as
    /// [`Env::foreground`] is true at start: `Background` while the app is not in the
    /// foreground, else `Active` or `Inactive` by the platform's last
    /// [`App::set_active`](crate::App::set_active).
    /// [`App::set_foreground`](crate::App::set_foreground) writes it in the same flush as
    /// [`Env::foreground`]. Only a change writes it.
    pub lifecycle: Signal<Lifecycle>,
    /// The device's language and region, as the host gave it at start
    /// ([`HostValues::with_locale`](crate::HostValues::with_locale)), else
    /// [`Locale::UNDETERMINED`]. Set on a change with
    /// [`App::set_locale`](crate::App::set_locale), which writes only a change.
    pub locale: Signal<Locale>,
    /// The platform's accent colour, as the host gave it at start
    /// ([`HostValues::with_system_accent`](crate::HostValues::with_system_accent)), else
    /// `None`: a platform with no accent setting, or a host that reads none. Set on a change
    /// with [`App::set_system_accent`](crate::App::set_system_accent), which refuses an accent
    /// that is not opaque. A look uses it only when the app passes it on (`framebind-widgets`:
    /// `look.with_accent(accent.into())`). A direct write of the signal is not checked.
    pub system_accent: Signal<Option<SystemAccent>>,
    /// The element the user last pressed, `None` at start: written on every touch `Down`
    /// with the element its press goes to (the nearest one on the hit path with a tap or
    /// press handler, else the innermost element hit, else `None` for a touch on nothing),
    /// on the press of a mouse's secondary button in the same way (no other button writes it),
    /// on every accessibility `Click` with its target, and with the scroller when an
    /// accessibility scroll or a key pages it (as a finger's scroll starts with a `Down`).
    /// It is written each time, an equal
    /// value too, so a binding that reads it runs on each press; it may name an element
    /// removed since. A widget learns from it that the user acted elsewhere: a shown password
    /// masks itself again when the press lands outside its field
    /// ([`BuildCx::within`] tells).
    pub press: Signal<Option<ElementId>>,
    /// Whether the user last acted with a finger or a pen: true after a press of one, false after
    /// a mouse's or a trackpad's press (its primary or its secondary button) and after a hardware
    /// key. It is written before [`Env::press`] and before the handlers of the press or the key run
    /// ([`BuildCx::on_down`]'s among them), only when it changes; what reads it runs with the app's
    /// next flush, which a key that nothing takes does not make. A hover, a wheel, a soft keyboard's
    /// key or edit and an accessibility action leave it as it is. At start and after each change of
    /// [`Env::density`], until the next press or key, it is what the density says: true at
    /// [`Density::Touch`].
    ///
    /// A widget reads it to show touch tools (a text field's selection handles) to a finger only. It
    /// says nothing of the pointer that hovers now, which may be another. A trackpad on Android
    /// counts as a finger, as the system reports it.
    pub touch_input: Signal<bool>,
}

/// Creates elements in the current scope and binds their properties.
///
/// Each element is removed (with its layout node and handlers) when the scope that created it
/// is disposed. Bindings are effects created inside that scope, so they stop with it.
///
/// Event handlers (`on_tap`, `on_tap_at`, `on_double_tap_at`, `on_press_change`, `on_long_press`,
/// `on_long_press_at`, `on_long_press_drag`, `on_pan`, `on_down`, `on_down_and_end`, `on_back`,
/// `on_reveal`, `on_activate`, `on_scroll_page`, `on_scroll_input`, `on_context_key`,
/// `on_secondary_click_at`, `accessibility_action`) run each call in a fresh scope below the scope current when they were
/// registered, disposed before the next call: what a call creates (a signal, an effect, a
/// [`ticker`](crate::ticker)) lives until the next call and goes with that scope, as what an
/// effect run creates lives until its next run. For `on_pan`, `on_press_change` and tickers
/// that is the next event or frame; keep
/// state that must last in the registering scope. An [`after`](crate::after) timer belongs to the registering scope
/// instead, so the next call does not cancel it; its callback runs in a call scope of its own
/// there, which the next timer of that scope disposes. A handler whose scope was disposed is
/// not called (`on_down`, `on_back`, `on_scroll_page` and `on_scroll_input` then return false).
pub struct BuildCx<'a> {
    pub(crate) tree: &'a Rc<RefCell<Tree>>,
    pub(crate) env: Env,
}

/// The name alone: it borrows the tree, which may be in use.
impl fmt::Debug for BuildCx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BuildCx").finish_non_exhaustive()
    }
}

/// `f`, each call run in a fresh scope below the scope current now, disposed before the next
/// call (see [`CallScopes`]): what a call creates lives until the next one instead of piling up
/// for as long as the handler lives, and goes with that scope. Once the scope is disposed `f`
/// is skipped and gives `R::default()`, as a binding stops with its scope.
pub(crate) fn owned<A, R: Default>(
    mut f: impl FnMut(A) -> R + 'static,
) -> impl FnMut(A) -> R + 'static {
    let mut calls = CallScopes::new();
    move |a| calls.run(|| f(a)).unwrap_or_default()
}

/// Writes what a layout binding gave. One function for every such binding, so that an app
/// holds the write once.
#[inline(never)]
fn write_layout(tree: &Weak<RefCell<Tree>>, e: ElementId, style: LayoutStyle) {
    if let Some(tree) = tree.upgrade() {
        tree.borrow_mut().set_layout(e, style);
    }
}

/// Writes what a visual binding gave. One function for every such binding, so that an app
/// holds the write once.
#[inline(never)]
fn write_visual(tree: &Weak<RefCell<Tree>>, e: ElementId, visual: Visual) {
    if let Some(tree) = tree.upgrade() {
        tree.borrow_mut().set_visual(e, visual);
    }
}

/// Writes what a transform binding gave. One function for every such binding, so that an app
/// holds the write once.
#[inline(never)]
fn write_transform(tree: &Weak<RefCell<Tree>>, e: ElementId, transform: Transform) {
    if let Some(tree) = tree.upgrade() {
        tree.borrow_mut().set_transform(e, transform);
    }
}

/// Writes what a semantics binding gave. One function for every such binding, so that an app
/// holds the write once.
#[inline(never)]
fn write_semantics(tree: &Weak<RefCell<Tree>>, e: ElementId, semantics: Semantics) {
    if let Some(tree) = tree.upgrade() {
        tree.borrow_mut().set_semantics(e, semantics);
    }
}

/// The tree while `e` is in it; `None` once the app or the element is gone.
fn tree_holding(tree: &Weak<RefCell<Tree>>, e: ElementId) -> Option<Rc<RefCell<Tree>>> {
    let tree = tree.upgrade()?;
    let holds = tree.borrow().elements.contains(e);
    holds.then_some(tree)
}

impl BuildCx<'_> {
    fn weak(&self) -> Weak<RefCell<Tree>> {
        Rc::downgrade(self.tree)
    }

    fn create(&mut self, text: Option<TextContent>) -> ElementId {
        let scope = Scope::current();
        let id = self.tree.borrow_mut().new_element(text, scope);
        if owner_disposed() {
            // Built by code still running after its owner was disposed: `on_cleanup` would
            // never run, so the element goes at once (its handle is dead, like a late signal's).
            let removed = self.tree.borrow_mut().remove(id);
            drop(removed);
            return id;
        }
        let tree = self.weak();
        on_cleanup(move || {
            if let Some(tree) = tree.upgrade() {
                let removed = tree.borrow_mut().remove(id);
                // Dropped here, with no borrow held: handlers may own values with a `Drop`.
                drop(removed);
            }
        });
        id
    }

    /// Runs `f` (which creates a binding effect) in `e`'s scope. Nothing happens when `e` was
    /// removed.
    pub(crate) fn in_scope_of(&self, e: ElementId, f: impl FnOnce()) {
        let Some(scope) = self.live_scope_of(e) else {
            return;
        };
        let _entered = scope.map(Scope::enter);
        f();
    }

    /// `e`'s scope, itself `None` for an element built in no scope; `None` when `e` was removed
    /// or that scope is gone.
    /// Apart from [`BuildCx::in_scope_of`], which is compiled for every closure, so that an app
    /// holds it once.
    #[inline(never)]
    fn live_scope_of(&self, e: ElementId) -> Option<Option<Scope>> {
        let scope = self.tree.borrow().elements.get(e)?.scope;
        scope.is_none_or(Scope::is_alive).then_some(scope)
    }

    /// A plain box: no content until children, a layout or a visual are bound.
    pub fn element(&mut self) -> ElementId {
        self.create(None)
    }

    /// A text leaf. `style` gives the text style, with `px` in dp (laid out at
    /// dp × scale × [`Env::font_scale`]), and the color. Changing the
    /// content or the style relayouts; changing only the color repaints. It is a layout leaf:
    /// children given to it are not laid out.
    pub fn text(
        &mut self,
        content: impl Fn() -> String + 'static,
        style: impl Fn() -> (TextStyle, Rgba) + 'static,
    ) -> ElementId {
        let id = self.create(Some(TextContent::new()));
        let tree = self.weak();
        self.in_scope_of(id, move || {
            let t = tree.clone();
            effect(move || {
                let value = content();
                if let Some(tree) = t.upgrade() {
                    tree.borrow_mut().set_text_content(id, value);
                }
            });
            effect(move || {
                let (text_style, color) = style();
                if let Some(tree) = tree.upgrade() {
                    tree.borrow_mut().set_text_style(id, text_style, color);
                }
            });
        });
        id
    }

    /// An element that paints with `paint`: a custom-drawn widget (a chart, a meter, a
    /// spinner). `style` gives its layout; it is a layout leaf sized by `style` alone, and
    /// children given to it are not kept. [`bind_layout`](Self::bind_layout),
    /// [`bind_visual`](Self::bind_visual) (a background, border or shadow drawn under what
    /// `paint` draws, and an opacity) and the handlers work on it as on any element.
    ///
    /// `paint` draws through a [`Painter`] in the element's own dp coordinates, clipped to its
    /// box (see [`Painter`] for the units, opacity and translation, and what it does with bad
    /// geometry). It runs every time the element is painted (each frame's scene is built
    /// whole), and is tracked like a binding: a change to a signal or memo it read asks for a
    /// repaint, with no relayout, rebuild or accessibility update. Read the theme
    /// ([`Env::dark`]) inside `paint` to resolve colours there, so a theme switch repaints the
    /// canvas. A canvas that reads nothing runs only with the frames that paint anyway.
    ///
    /// `paint` runs inside the paint walk: it may read signals and memos, and must not create
    /// signals, memos, effects or scopes, register cleanups, or set signals (debug builds
    /// panic). What it reads must live as long as the element, as for
    /// [`bind_semantics`](Self::bind_semantics) (debug builds check that too). Nor may it reach the
    /// app's tree, which the walk holds: an [`Editable`](crate::Editable) query panics there,
    /// and a [`within`](Self::within) test gives false.
    ///
    /// A canvas has no accessibility role of its own (it is a
    /// [`Role::Group`](crate::Role::Group) with nothing in it): give it
    /// [`bind_semantics`](Self::bind_semantics), an [`Role::Image`](crate::Role::Image) with a label
    /// for a chart, or hide it when it only decorates.
    ///
    /// ```
    /// use framebind_core::{BuildCx, Dimension, ElementId, LayoutStyle, PaintRect, Rgba, Signal};
    ///
    /// /// A bar `level` (0..=1) of the way across a 120 × 8 dp track.
    /// fn meter(cx: &mut BuildCx, level: Signal<f32>) -> ElementId {
    ///     let dark = cx.env().dark;
    ///     let style = LayoutStyle {
    ///         width: Dimension::Dp(120.0),
    ///         height: Dimension::Dp(8.0),
    ///         ..LayoutStyle::default()
    ///     };
    ///     cx.canvas(style, move |p| {
    ///         let (track, bar) = if dark.get() {
    ///             (Rgba(60, 60, 60, 255), Rgba(140, 180, 255, 255))
    ///         } else {
    ///             (Rgba(220, 220, 220, 255), Rgba(30, 90, 200, 255))
    ///         };
    ///         let (w, h) = p.size();
    ///         p.fill_rect(PaintRect::new(0.0, 0.0, w, h), [h / 2.0; 4], track);
    ///         let filled = w * level.get().clamp(0.0, 1.0);
    ///         p.fill_rect(PaintRect::new(0.0, 0.0, filled, h), [h / 2.0; 4], bar);
    ///     })
    /// }
    /// ```
    pub fn canvas(
        &mut self,
        style: LayoutStyle,
        paint: impl Fn(&mut Painter<'_>) + 'static,
    ) -> ElementId {
        let id = self.create(None);
        self.tree.borrow_mut().set_layout(id, style);
        let scope = self.tree.borrow().elements.get(id).and_then(|e| e.scope);
        let mut tracking = None;
        let tree = self.weak();
        // In a scope of its own inside the element's: the debug check that `paint` reads
        // nothing its element outlives then sees the element's scope as outliving the tracker.
        self.in_scope_of(id, || {
            let binding = create_scope(None);
            let t = binding.run(|| {
                tracker(move || {
                    if let Some(tree) = tree.upgrade() {
                        tree.borrow_mut().paint_dirty = true;
                    }
                })
            });
            tracking = Some((binding, t));
        });
        let canvas = Canvas::new(Box::new(paint), scope, tracking);
        let refused = self.tree.borrow_mut().set_canvas(id, canvas);
        // Dropped with no borrow held: the callback may own values with a `Drop`.
        drop(refused);
        id
    }

    /// A square element of `size` dp showing `icon` in `color`, which re-runs when what it reads
    /// changes: a change of colour repaints, with no relayout and no accessibility update. The
    /// colour is final: resolve a theme role inside `color` (reading [`Env::dark`]), as a widget
    /// does, so a theme switch recolours the icon.
    ///
    /// The icon is drawn as large as the shorter side of the element's content box, centred in
    /// it. The element is `size` dp square and does not shrink. A
    /// [`bind_layout`](Self::bind_layout) replaces that style; a width or height it leaves on
    /// auto is still `size` plus the padding on that axis, so a binding that only adds padding
    /// (a larger touch target) keeps the icon at `size`, and one that sets a width or height
    /// sizes the box, and the icon with it. Its outline is rasterised once per pixel
    /// size into the glyph atlas, as a glyph is, and tinted when drawn (see [`IconData`]); a
    /// size that is not finite or positive draws nothing. An icon that cannot be drawn (too big
    /// for the atlas, or malformed path data) draws nothing and raises one
    /// [warning](crate::App::take_warnings). It is a layout leaf: children given to it are not
    /// kept.
    ///
    /// An icon has no accessibility role of its own: give it [`bind_semantics`](Self::bind_semantics), an
    /// [`Role::Image`](crate::Role::Image) with a label when it means something, or hide it when
    /// a text beside it says the same.
    pub fn icon(
        &mut self,
        icon: IconData,
        size: f32,
        color: impl Fn() -> Rgba + 'static,
    ) -> ElementId {
        let id = self.create(None);
        {
            let mut tree = self.tree.borrow_mut();
            tree.set_icon(id, icon, size);
            // Width and height on auto: `size` (see `Tree::set_layout`).
            let style = LayoutStyle {
                shrink: 0.0,
                ..LayoutStyle::default()
            };
            tree.set_layout(id, style);
        }
        let tree = self.weak();
        self.in_scope_of(id, move || {
            effect(move || {
                let color = color();
                if let Some(tree) = tree.upgrade() {
                    tree.borrow_mut().set_icon_color(id, color);
                }
            });
        });
        id
    }

    /// Replaces `parent`'s children, in paint order. Dead ids, duplicates, `parent` itself and
    /// its ancestors are ignored; a child that had another parent is moved.
    pub fn set_children(&mut self, parent: ElementId, children: &[ElementId]) {
        self.tree.borrow_mut().set_children(parent, children);
    }

    /// Binds `e`'s layout style. Re-runs when what `f` reads changes, and relayouts when the
    /// style differs.
    ///
    /// One layout binding per element: each run writes the whole [`LayoutStyle`], so a later
    /// call on `e` replaces the earlier binding, which never runs again (as for
    /// [`BuildCx::bind_semantics`]).
    pub fn bind_layout(&mut self, e: ElementId, f: impl Fn() -> LayoutStyle + 'static) {
        let tree = self.weak();
        self.rebind(
            e,
            |element| &mut element.layout_binding,
            move || {
                effect(move || {
                    let style = f();
                    write_layout(&tree, e, style);
                });
            },
        );
    }

    /// Binds `e`'s visual. Re-runs when what `f` reads changes, and repaints (without a
    /// relayout) when the visual differs.
    ///
    /// One `bind_visual` per element: each run writes the whole [`Visual`], so a later call on
    /// `e` replaces the earlier binding (background, border, shadow, radii and opacity alike),
    /// which never runs again. Put every visual property of an element in one binding.
    pub fn bind_visual(&mut self, e: ElementId, f: impl Fn() -> Visual + 'static) {
        let tree = self.weak();
        self.rebind(
            e,
            |element| &mut element.visual_binding,
            move || {
                effect(move || {
                    let visual = f();
                    write_visual(&tree, e, visual);
                });
            },
        );
    }

    /// Binds the paint transform of `e`'s children (its own box stays put): `f` gives it (a
    /// [`Transform::translate`] in dp, or a [`Transform::scale`]), and it re-runs when what `f`
    /// reads changes. A change repaints without a relayout: layout frames
    /// ([`App::layout_of`](crate::App::layout_of), frame signals) do not move.
    /// The children are hit where they are drawn, and a handler's position is in a child's own
    /// dp as laid out (see [`Transform`] for what else follows a scale). Each coordinate is
    /// clamped to ±`MAX_DP`, and NaN and an infinity are 0. The scale is clamped to
    /// [`MIN_TRANSFORM_SCALE`](crate::MIN_TRANSFORM_SCALE)..=
    /// [`MAX_TRANSFORM_SCALE`](crate::MAX_TRANSFORM_SCALE), NaN is 1 and an infinity is the
    /// nearest limit; each pivot fraction is clamped to 0..=1, NaN is 0.5 and an infinity the
    /// nearest end. A scale is painted about the pivot (see [`Transform`]); a scale of 0 paints
    /// none of the subtree, and a scale of exactly 1 paints what no transform paints.
    ///
    /// With [`Visual::clip`] on `e`, this is a scroll viewport: the children move under a clip
    /// that stays put, and any descendant whose box (with its shadow) lies wholly outside the
    /// current clip is culled: none of its subtree is painted or hit (layout still runs). A
    /// descendant that overflows an ancestor lying outside the clip is culled with it.
    ///
    /// One transform binding per element: a later call on `e` replaces the earlier binding,
    /// which never runs again.
    pub fn bind_transform(&mut self, e: ElementId, f: impl Fn() -> Transform + 'static) {
        let tree = self.weak();
        self.rebind(
            e,
            |element| &mut element.transform_binding,
            move || {
                effect(move || {
                    let t = f();
                    write_transform(&tree, e, t);
                });
            },
        );
    }

    /// Makes a touch reach `e` up to `outset` past its box on each side (dp as laid out, scaled
    /// with `e`'s zoom, the product of its ancestors' [scales](BuildCx::bind_transform), as
    /// padding is), once: as [`BuildCx::bind_hit_outset`] with a constant, without an effect.
    pub fn set_hit_outset(&mut self, e: ElementId, outset: Edges) {
        self.tree.borrow_mut().set_hit_outset(e, outset);
    }

    /// Makes a touch reach `e` up to the outset `f` gives past its box on each side, so the tap
    /// area can be larger than what `e` draws (Apple draws a 34.5 pt button in a 44 pt tap
    /// area). It re-runs when what `f` reads changes. The outset is not part of layout and
    /// draws nothing; accessibility bounds stay the drawn box. A negative, NaN or infinite side
    /// is 0 and a huge one is [`MAX_DP`](crate::MAX_DP); a side is scaled with `e`'s zoom (the
    /// product of its ancestors' scales), as padding is. It never reaches past a clipping
    /// ancestor, and an element with no visible part of its box has none.
    ///
    /// Where outsets overlap, an element's own box wins over a neighbour's outset (painted
    /// before or after it), and a box painted later covers an outset. An outset wins over the
    /// own box of an ancestor, so the outset of a button inside a card reaches the card's
    /// padding. Between two outsets the one whose box is nearer to the touch wins, and a tie
    /// goes to the one painted later. A pass-through element has no outset. An outset takes a
    /// point only from an ancestor's own box, so a control painted over other elements (a
    /// floating or [`on_top`](BuildCx::set_on_top) button over a list) gets no extra area over
    /// their boxes. Hover and wheel input follow the same test.
    ///
    /// A handler such as [`BuildCx::on_tap_at`] can be given a point outside `0..size`, up to
    /// the outset away; a widget that turns the point into an index or a caret position clamps
    /// it first.
    ///
    /// The hit boxes are recorded at paint, so a change takes effect at the next frame. One
    /// outset binding per element: a later call on `e` replaces the earlier binding, which never
    /// runs again. [`BuildCx::set_hit_outset`] leaves the binding in place: its next run
    /// overwrites the value set.
    pub fn bind_hit_outset(&mut self, e: ElementId, f: impl Fn() -> Edges + 'static) {
        let tree = self.weak();
        self.rebind(
            e,
            |element| &mut element.hit_outset_binding,
            move || {
                effect(move || {
                    let outset = f();
                    if let Some(tree) = tree.upgrade() {
                        tree.borrow_mut().set_hit_outset(e, outset);
                    }
                });
            },
        );
    }

    /// Makes `e`'s own box pass input through (`true`) or not, once: as
    /// [`BuildCx::bind_pass_through`] with a constant, without an effect.
    pub fn set_pass_through(&mut self, e: ElementId, through: bool) {
        self.tree.borrow_mut().set_pass_through(e, through);
    }

    /// Makes `e`'s own box pass input through while `f` gives true: a touch there reaches what
    /// is painted below it, as if `e` were not there. Its descendants are hit as usual where
    /// they are drawn. Painting is unchanged (a pass-through scrim still shows). It re-runs when
    /// what `f` reads changes, and takes effect at once, before the next frame.
    ///
    /// One pass-through binding per element: a later call on `e` replaces the earlier
    /// binding, which never runs again. [`BuildCx::set_pass_through`] leaves the binding in
    /// place: its next run overwrites the value set.
    pub fn bind_pass_through(&mut self, e: ElementId, f: impl Fn() -> bool + 'static) {
        let tree = self.weak();
        self.rebind(
            e,
            |element| &mut element.pass_through_binding,
            move || {
                effect(move || {
                    let through = f();
                    if let Some(tree) = tree.upgrade() {
                        tree.borrow_mut().set_pass_through(e, through);
                    }
                });
            },
        );
    }

    /// Makes `f` the back handler: [`App::back`](crate::App::back) calls it with each back
    /// event, and returns what it returns (true: handled; false: the platform's turn, which
    /// leaves the app on Android). `enabled` says whether it would handle a back now
    /// ([`App::can_go_back`](crate::App::can_go_back)); the platform asks it to decide whether
    /// to send back events at all (a back on the root screen must reach the platform without
    /// a round trip). Every event goes to `f` whatever `enabled` says.
    ///
    /// One handler is active: the one registered last whose element is alive. When `e` is
    /// removed, the one registered before it takes over. A later call on `e` replaces its
    /// handler and makes it the latest. Nested navigators are not supported: an inner one
    /// would shadow the outer one.
    pub fn on_back(
        &mut self,
        e: ElementId,
        enabled: Signal<bool>,
        f: impl FnMut(BackEvent) -> bool + 'static,
    ) {
        let mut handler: Option<BackHandler> = Some(Box::new(owned(f)));
        {
            let mut tree = self.tree.borrow_mut();
            if let Some(element) = tree.elements.get_mut(e) {
                std::mem::swap(&mut element.on_back, &mut handler);
                element.back_enabled = Some(enabled);
                tree.register_back_target(e);
            }
        }
        drop(handler);
    }

    /// Calls `f` when a touch goes down on `e` or an element below it, before any press shows.
    /// When `f` returns true the touch is swallowed: nothing is pressed, tapped or long-pressed
    /// for that gesture, though pans may still claim it. A scroll view uses this to stop a
    /// fling: the touch that stops it does not tap the row under the finger. An element that
    /// needs to hear when a touch it swallowed ends uses
    /// [`on_down_and_end`](BuildCx::on_down_and_end) instead.
    ///
    /// Every `on_down` on the touched path is called, innermost first. Only the first pointer
    /// counts, as for the other recognizers. One handler per element: a later call replaces
    /// the earlier one, and the handlers of an earlier `on_down_and_end`.
    pub fn on_down(&mut self, e: ElementId, mut f: impl FnMut() -> bool + 'static) {
        let mut f = owned(move |()| f());
        self.set_down_handler(e, Box::new(move |call| call == DownCall::Down && f(())));
    }

    /// [`on_down`](BuildCx::on_down) with `down`, and calls `end` once when a touch that `down`
    /// swallowed ends without `e`'s own pan taking it: at the touch's `Up` or `Cancel` while no
    /// pan has claimed it, or when the pan of another element claims it (before that pan's
    /// `Start`). A touch `e`'s own pan claims goes on as that pan's events instead, and a touch
    /// `down` did not swallow calls no `end`. A scroll view uses it to let go of the content a
    /// finger held still after stopping a fling.
    ///
    /// The elements that swallowed one touch hear its end innermost first. An element removed
    /// during the touch drops out with no call. A `Down` that comes while an earlier touch is
    /// open (its `Up` or `Cancel` lost) runs `down` for the new touch first, then ends the
    /// earlier one; hosts send a cancel before each new first `Down`, so this does not happen
    /// with them. [`BuildCx::bind_enabled`] gates neither. One
    /// pair per element, sharing the slot of `on_down`: a later call of either replaces it.
    pub fn on_down_and_end(
        &mut self,
        e: ElementId,
        mut down: impl FnMut() -> bool + 'static,
        mut end: impl FnMut() + 'static,
    ) {
        let mut down = owned(move |()| down());
        let mut end = owned(move |()| end());
        self.set_down_handler(
            e,
            Box::new(move |call| match call {
                DownCall::Down => down(()),
                DownCall::End => {
                    end(());
                    false
                }
            }),
        );
    }

    /// Makes `handler` `e`'s down handler, dropping the one it replaces with no borrow held.
    fn set_down_handler(&mut self, e: ElementId, handler: DownHandler) {
        let mut handler = Some(handler);
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.on_down, &mut handler);
        }
        drop(handler);
    }

    /// Calls `f(true)` when the pointer enters `e` and `f(false)` when it leaves, for a mouse or
    /// trackpad pointer that is not pressed ([`App::hover`](crate::App::hover)). The hovered
    /// element is the nearest one on the hit path under the pointer that has a hover handler,
    /// so the pointer over a child with a handler is not over its parent: the parent's `f`
    /// runs with `false` as the child's runs with `true`, and the other way back.
    ///
    /// A hover is not a press. It never enters the gesture arena, never taps, and changes
    /// neither the focus nor [`Env::press`]. A touch never hovers. The element's
    /// [enabled value](BuildCx::bind_enabled) is not checked: a hover handler of a widget that
    /// can be disabled checks it itself.
    ///
    /// An element removed while hovered ends its hover with no call. One hover handler per
    /// element: a later `on_hover_change` on `e` replaces the earlier handler, which is dropped.
    pub fn on_hover_change(&mut self, e: ElementId, f: impl FnMut(bool) + 'static) {
        let mut handler: Option<HoverHandler> = Some(Box::new(owned(f)));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.on_hover_change, &mut handler);
        }
        drop(handler);
    }

    /// Sets the cursor [`App::cursor`](crate::App::cursor) gives while the pointer is over `e` or
    /// an element below it that sets none. Nothing is repainted: the host reads it after each
    /// hover. A later call replaces the earlier cursor; [`Cursor::Default`] on `e` overrides an
    /// ancestor's.
    pub fn set_cursor(&mut self, e: ElementId, cursor: Cursor) {
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            element.cursor = Some(cursor);
        }
    }

    /// Calls `f` after a press on `e` ends within the touch slop, unless a pan or a long press
    /// won the gesture, or the tap is the second of a double tap on an `e` that has
    /// [`on_double_tap_at`](BuildCx::on_double_tap_at).
    ///
    /// One tap handler per element: a later `on_tap` on `e` replaces the earlier handler, which
    /// is dropped.
    pub fn on_tap(&mut self, e: ElementId, mut f: impl FnMut() + 'static) {
        let mut f = owned(move |()| f());
        let mut handler: Option<TapHandler> = Some(Box::new(move || f(())));
        {
            let mut tree = self.tree.borrow_mut();
            let tree = &mut *tree;
            if let Some(element) = tree.elements.get_mut(e) {
                std::mem::swap(&mut element.on_tap, &mut handler);
                // It may make a button of `e` (see `BuildCx::bind_semantics`).
                tree.a11y_dirty = true;
            }
        }
        // The replaced (or refused) handler is dropped with no borrow held.
        drop(handler);
    }

    /// A tap, as [`on_tap`](BuildCx::on_tap), with where the pointer went down in `e`'s local
    /// dp (from its border box's top-left, where it was painted then; ancestors' transforms
    /// included). `on_tap` and `on_tap_at` may both be set: both fire, `on_tap` first.
    ///
    /// One handler per element: a later call replaces the earlier one.
    pub fn on_tap_at(&mut self, e: ElementId, f: impl FnMut(f32, f32) + 'static) {
        self.set_point_handler(e, f, |el| &mut el.on_tap_at);
    }

    /// Calls `f` for a double tap on `e`: a tap whose `Down` comes within 300 ms of the
    /// previous tap's `Up` on `e`, and within 100 dp of that tap's `Down` (Android's
    /// `DOUBLE_TAP_TIMEOUT` and `DOUBLE_TAP_SLOP`), with nothing but those two taps in between.
    /// `f` gets where the second tap went down, in `e`'s local dp (as
    /// [`on_tap_at`](BuildCx::on_tap_at)).
    ///
    /// The first tap fires `on_tap` and `on_tap_at` at once (nothing waits to see whether a
    /// second follows); the second fires `f` instead of them. Its press shows as usual. A third
    /// tap starts a new pair. Without this handler taps are unchanged.
    ///
    /// One handler per element: a later call replaces the earlier one.
    pub fn on_double_tap_at(&mut self, e: ElementId, f: impl FnMut(f32, f32) + 'static) {
        self.set_point_handler(e, f, |el| &mut el.on_double_tap_at);
    }

    /// A long press, as [`on_long_press`](BuildCx::on_long_press), with where the pointer went
    /// down in `e`'s local dp (as [`on_tap_at`](BuildCx::on_tap_at)). Both may be set: both
    /// fire, `on_long_press` first.
    ///
    /// One handler per element: a later call replaces the earlier one.
    pub fn on_long_press_at(&mut self, e: ElementId, f: impl FnMut(f32, f32) + 'static) {
        self.set_point_handler(e, f, |el| &mut el.on_long_press_at);
    }

    /// Calls `f` with the pointer's moves after a long press on `e` won the gesture, so a long
    /// press can go on as a drag (a text field extends its selection by word). `e` must have
    /// [`on_long_press`](BuildCx::on_long_press) or
    /// [`on_long_press_at`](BuildCx::on_long_press_at), and be the element the long press goes
    /// to; on its own this handler does nothing.
    ///
    /// After the long press fires, `f` gets a [`PanPhase::Update`](crate::PanPhase::Update) per
    /// move, then `End` (with the release velocity) on `Up`, or `Cancel` when the gesture is
    /// cancelled, as a pan does after its `Start`; there is no `Start`, since the long press
    /// began it. Positions are as in a pan (`dx` and `dy` from the `Down`, `x` and `y` in `e`'s
    /// local dp where it was last painted).
    /// No pan claims a gesture a long press won, so the drag never scrolls an ancestor. When
    /// `e` is removed during the drag, the drag ends with no further call.
    ///
    /// One handler per element: a later call replaces the earlier one.
    pub fn on_long_press_drag(&mut self, e: ElementId, f: impl FnMut(PanEvent) + 'static) {
        let mut handler: Option<PanHandler> = Some(Box::new(owned(f)));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.on_long_press_drag, &mut handler);
        }
        drop(handler);
    }

    fn set_point_handler(
        &mut self,
        e: ElementId,
        mut f: impl FnMut(f32, f32) + 'static,
        slot: fn(&mut Element) -> &mut Option<PointHandler>,
    ) {
        let mut f = owned(move |(x, y)| f(x, y));
        let mut handler: Option<PointHandler> = Some(Box::new(move |x, y| f((x, y))));
        {
            let mut tree = self.tree.borrow_mut();
            let tree = &mut *tree;
            if let Some(element) = tree.elements.get_mut(e) {
                std::mem::swap(slot(element), &mut handler);
                // A tap handler may make a button of `e` (see `BuildCx::bind_semantics`); the others
                // only cost a rebuild.
                tree.a11y_dirty = true;
            }
        }
        drop(handler);
    }

    /// Calls `f(true)` when a press on `e` starts and `f(false)` when it ends (lifted, moved
    /// beyond the slop, cancelled, or lost to a pan or a long press). Below a
    /// [`scrollable`](BuildCx::set_scrollable) element the start shows 100 ms late.
    ///
    /// One press handler per element: a later `on_press_change` on `e` replaces the earlier
    /// handler, which is dropped. A press on an element without handlers goes to its nearest ancestor
    /// that has one (see [`App::pointer`](crate::App::pointer)).
    pub fn on_press_change(&mut self, e: ElementId, f: impl FnMut(bool) + 'static) {
        let mut handler: Option<PressHandler> = Some(Box::new(owned(f)));
        {
            let mut tree = self.tree.borrow_mut();
            let tree = &mut *tree;
            if let Some(element) = tree.elements.get_mut(e) {
                std::mem::swap(&mut element.on_press, &mut handler);
                // It may make a button of `e` (see `BuildCx::bind_semantics`).
                tree.a11y_dirty = true;
            }
        }
        drop(handler);
    }

    /// Calls `f` when a press on `e` (or on an element below it) stays within the touch slop for
    /// 500 ms. It wins the gesture: the press ends (`on_press_change(false)`), and no tap or pan
    /// follows (an [`on_long_press_drag`](BuildCx::on_long_press_drag) may follow the pointer).
    /// A long press on an element below that also has one goes to that one.
    ///
    /// One long-press handler per element: a later call replaces the earlier handler.
    pub fn on_long_press(&mut self, e: ElementId, mut f: impl FnMut() + 'static) {
        let mut f = owned(move |()| f());
        let mut handler: Option<LongPressHandler> = Some(Box::new(move || f(())));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.on_long_press, &mut handler);
        }
        drop(handler);
    }

    /// Calls `f` with the steps of a drag on `e` (or on an element below it) along `axis`.
    ///
    /// The pan claims the gesture once the pointer moves more than 8 dp along `axis` (and, for
    /// one axis, more along it than across it), unless a pan on an element nearer the pointer
    /// claims first. Then `f` gets [`PanPhase::Start`](crate::PanPhase::Start), an `Update`
    /// per move, and `End` (with the release velocity) or `Cancel`. The other recognizers are
    /// rejected: the press ends without a tap. When `e` is removed during its pan, the pan ends
    /// with no further call (its handler went with it).
    ///
    /// One pan handler per element: a later call replaces the earlier handler and axis (a
    /// gesture already started keeps the axis it started with).
    pub fn on_pan(&mut self, e: ElementId, axis: Axis, f: impl FnMut(PanEvent) + 'static) {
        let mut handler: Option<PanHandler> = Some(Box::new(owned(f)));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.on_pan, &mut handler);
            element.pan_axis = axis;
        }
        drop(handler);
    }

    /// Paints `e` and its subtree after the whole tree, so it sits above every sibling and
    /// every other element (handles, menus), and without its ancestors' clips: it shows (and is
    /// not culled) outside a clipping ancestor. The one clip it keeps is its nearest clipping
    /// scroller's (a [`scrollable`](BuildCx::set_scrollable) ancestor with
    /// [`Visual::clip`]), so a field's handles and menu never show over what lies outside
    /// the scroll view the field is in: it is cut there, and culled (not painted or hit)
    /// wholly outside it. It still lays out in place, inherits its
    /// ancestors' opacity and transforms, and is hit where it is drawn, before anything below
    /// it. On-top elements paint in the order the paint walk meets them; one inside another
    /// paints after it. An on-top element inside a culled ancestor (one wholly outside a clip)
    /// is not painted. `false` also ends a [window cover](BuildCx::set_covers_window).
    ///
    /// A repaint, never a relayout.
    pub fn set_on_top(&mut self, e: ElementId, on_top: bool) {
        self.tree.borrow_mut().set_on_top(e, on_top);
    }

    /// Paints `e` and its subtree [on top](BuildCx::set_on_top) and from the window's top-left
    /// corner, wherever its parent is, so that what covers the window (a dialog's scrim) reaches
    /// its edges from inside a padded, scrolled or scaled page. Its own place in its parent is not
    /// used, no clip cuts it, its scroller's neither, and it is drawn at its laid-out size whatever
    /// its ancestors' transforms are; it inherits their opacity. It is hit, and read by
    /// accessibility services, where it is drawn.
    ///
    /// Its layout is still inside its parent: give it a
    /// [`Position::Absolute`](crate::Position::Absolute) box of [`Env::window_size`], as a
    /// percentage or two opposite insets are the parent's. An ancestor that is not painted (wholly
    /// outside a clip) takes it along. `false` ends both, the on-top painting too.
    ///
    /// A repaint, never a relayout.
    pub fn set_covers_window(&mut self, e: ElementId, covers: bool) {
        self.tree.borrow_mut().set_covers_window(e, covers);
    }

    /// Binds what `e` tells accessibility services. Re-runs when what `f` reads changes; a
    /// change marks the accessibility tree for a rebuild, without a relayout or a repaint.
    ///
    /// Without a binding an element has defaults: a [`text`](BuildCx::text) element is a
    /// [`Role::Label`](crate::Role::Label) whose value is its content (an
    /// [editor](BuildCx::editable) gets no value from here: its text input gives it), an
    /// element with [`on_tap`](BuildCx::on_tap), [`on_tap_at`](BuildCx::on_tap_at) or
    /// [`on_press_change`](BuildCx::on_press_change) is a [`Role::Button`](crate::Role::Button)
    /// with no label (its descendants name it), and anything else is a [`Role::Group`](crate::Role::Group).
    /// A binding replaces the defaults whole.
    ///
    /// One semantics binding per element: a later call on `e` replaces the earlier binding,
    /// which never runs again. So a caller can hide or rename an element a widget has bound
    /// (a button's label text), and a change to what the widget's binding read does not undo
    /// it.
    ///
    /// Lifetime: the binding lives as long as `e` (it runs in `e`'s scope, whichever scope
    /// calls this), so what `f` reads must live that long too. A signal made in a scope below
    /// `e`'s (a handler's call, an effect run, a child scope disposed first) can go while `e`
    /// stays, and the binding's next run would then read a disposed signal and panic. Debug
    /// builds assert this on every run: a binding that read such a signal or memo fails with
    /// "a semantics binding read a signal that its element outlives". (Signals from the
    /// binding's own run, from `e`'s own scope or an ancestor of it, or from an unrelated root
    /// scope pass: they live at least as long, as far as can be told.)
    pub fn bind_semantics(&mut self, e: ElementId, f: impl Fn() -> Semantics + 'static) {
        let tree = self.weak();
        #[cfg(debug_assertions)]
        let scope = self.tree.borrow().elements.get(e).and_then(|el| el.scope);
        self.rebind(
            e,
            |element| &mut element.semantics_binding,
            move || {
                effect(move || {
                    let semantics = f();
                    #[cfg(debug_assertions)]
                    debug_assert!(
                        !scope.is_some_and(|s| s.is_alive() && reads_below(s)),
                        "a semantics binding read a signal that its element outlives (made in a \
                         scope below the element's): it would panic once that scope goes"
                    );
                    write_semantics(&tree, e, semantics);
                });
            },
        );
    }

    /// Runs `bind` in a new scope inside `e`'s and keeps that scope in `e`'s `slot`, disposing
    /// the one it replaces, so only the latest binding of that kind ever runs again. The old
    /// scope is disposed after the new binding's first run and with no tree borrow held. For
    /// a removed `e`, nothing runs.
    pub(crate) fn rebind(
        &mut self,
        e: ElementId,
        slot: fn(&mut Element) -> &mut Option<Scope>,
        bind: impl FnOnce(),
    ) {
        let Some(scope) = self.scope_for_binding(e) else {
            return;
        };
        scope.run(bind);
        self.keep_binding(e, slot, scope);
    }

    /// A new scope inside `e`'s; `None` when `e` was removed. Apart from [`BuildCx::rebind`], which
    /// is compiled for every binding, so that an app holds it once.
    #[inline(never)]
    fn scope_for_binding(&self, e: ElementId) -> Option<Scope> {
        let mut made = None;
        self.in_scope_of(e, || made = Some(create_scope(None)));
        made
    }

    /// Puts a binding's scope in `e`'s `slot` and disposes the one it replaces. Apart from
    /// [`BuildCx::rebind`], as [`BuildCx::scope_for_binding`] is.
    #[inline(never)]
    fn keep_binding(
        &self,
        e: ElementId,
        slot: fn(&mut Element) -> &mut Option<Scope>,
        scope: Scope,
    ) {
        let old = match self.tree.borrow_mut().elements.get_mut(e) {
            Some(element) => slot(element).replace(scope),
            // Removed by its own binding's first run: the new scope goes too.
            None => Some(scope),
        };
        // Disposing twice (a scope already gone with its element's) does nothing.
        if let Some(old) = old {
            old.dispose();
        }
    }

    /// What an accessibility click on `e` does, instead of its tap handlers (which a click
    /// without this calls).
    ///
    /// One handler per element: a later call replaces the earlier one, which is dropped.
    pub fn on_activate(&mut self, e: ElementId, mut f: impl FnMut() + 'static) {
        let mut f = owned(move |()| f());
        let mut handler: Option<ActivateHandler> = Some(Box::new(move || f(())));
        {
            let mut tree = self.tree.borrow_mut();
            let tree = &mut *tree;
            if let Some(element) = tree.elements.get_mut(e) {
                std::mem::swap(&mut element.on_activate, &mut handler);
                tree.a11y_dirty = true;
            }
        }
        // The replaced (or refused) handler is dropped with no borrow held.
        drop(handler);
    }

    /// Makes the elements inside `e` one Tab stop (`on`), or one stop each again (`!on`).
    ///
    /// - Tab and Shift+Tab pass the whole group in one step. They page no scroller that the group
    ///   holds, nor one that is the group.
    /// - A Tab move into the group from outside lands on the member whose
    ///   [`Semantics::selected`] is true, or the [`Role::Radio`](crate::Role::Radio) whose
    ///   [`Semantics::toggled`] is true, also when a scroller has it out of view: the focus
    ///   scrolls it in. With no such member it lands on the first one (the last, going
    ///   backwards).
    /// - Up, Down, Left and Right move inside the group, in the focus order, and stop at its
    ///   ends: they do not wrap, leave the group or page a scroll view. A member that a
    ///   scroller has out of view is scrolled in by the focus. Arrows from outside a
    ///   group are plain moves.
    /// - Enter, Space and clicks are unchanged, and so is the accessibility tree: a service
    ///   still reaches every member.
    ///
    /// Groups do not nest: where a group holds another, the outer one decides, and the inner
    /// flag changes nothing. The flag reads when a key arrives, so no repaint follows it.
    pub fn set_focus_group(&mut self, e: ElementId, on: bool) {
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            element.focus_group = on;
        }
    }

    /// Calls `f` when [`App::key_event`](crate::App::key_event) gets `key` with exactly `mods`,
    /// while `e` is painted, not hidden and not behind a shown modal element: an app-level
    /// shortcut. `key_event` then returns true.
    ///
    /// A shortcut only sees a key the framework left unhandled. In the order the keys are tried:
    /// Tab, the context-menu key, the focused field's own keys (a field that takes Ctrl+A keeps
    /// it), the keys an element claims ([`on_key`](Self::on_key)), the keys of a focused
    /// [adjustable](Self::on_adjust) element, the focus moves of the arrow keys, and Enter and
    /// Space on the focused element. Only what none of them takes reaches a
    /// shortcut. A repeat of a held key is taken with no call.
    /// A shortcut does not switch the keyboard focus ring on.
    ///
    /// With several bindings of one key, the one made last runs among those that are shown. One
    /// binding per element, key and modifiers: a later call replaces the earlier one, which is
    /// dropped. It runs as the other handlers do (a fresh scope below the current one for each
    /// call).
    pub fn on_shortcut(
        &mut self,
        e: ElementId,
        key: Key,
        mods: Modifiers,
        mut f: impl FnMut() + 'static,
    ) {
        let mut f = owned(move |()| f());
        let mut handler: Option<ActivateHandler> = Some(Box::new(move || f(())));
        {
            let mut tree = self.tree.borrow_mut();
            let tree = &mut *tree;
            if let Some(element) = tree.elements.get_mut(e) {
                match element
                    .shortcuts
                    .iter_mut()
                    .find(|s| s.key == key && s.mods == mods)
                {
                    Some(slot) => std::mem::swap(&mut slot.handler, &mut handler),
                    None => element.shortcuts.push(ShortcutSlot {
                        key,
                        mods,
                        handler: handler.take(),
                    }),
                }
                tree.register_shortcut_target(e);
            }
        }
        // The replaced (or refused) handler is dropped with no borrow held.
        drop(handler);
    }

    /// Calls `f` for the context-menu key ([`Key::ContextMenu`](crate::Key::ContextMenu)) while
    /// `e` or an element inside it has the focus: the nearest such handler from the focus up
    /// takes the key ([`App::key_event`](crate::App::key_event)), unless its element is
    /// disabled. This is how a keyboard reaches what a gesture or a long press offers (a swipe
    /// row's actions).
    ///
    /// One handler per element: a later call replaces the earlier one, which is dropped.
    pub fn on_context_key(&mut self, e: ElementId, mut f: impl FnMut() + 'static) {
        let mut f = owned(move |()| f());
        let mut handler: Option<ActivateHandler> = Some(Box::new(move || f(())));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.on_context_key, &mut handler);
        }
        // The replaced (or refused) handler is dropped with no borrow held.
        drop(handler);
    }

    /// Scrolls `e` by a page for an accessibility service: `f` gets the [`ScrollStep`] and
    /// returns true when the view moved (false at its end).
    ///
    /// One handler per element: a later call replaces the earlier one, which is dropped.
    pub fn on_scroll_page(&mut self, e: ElementId, f: impl FnMut(ScrollStep) -> bool + 'static) {
        let mut handler: Option<ScrollPageHandler> = Some(Box::new(owned(f)));
        {
            let mut tree = self.tree.borrow_mut();
            let tree = &mut *tree;
            if let Some(element) = tree.elements.get_mut(e) {
                std::mem::swap(&mut element.on_scroll_page, &mut handler);
                tree.a11y_dirty = true;
            }
        }
        drop(handler);
    }

    /// Calls `f` with the wheel and trackpad scrolling that reaches `e` along `axis`, as an
    /// [`AxisScroll`] in dp and dp/s. `f` returns whether the view moved: true takes the scroll
    /// (for [`AxisScroll::Begin`], true takes the hold of the whole trackpad scroll; its
    /// `delta_dp` is the first move, which a view at its edge refuses), false (the view is at
    /// its edge) passes it to the element around `e`
    /// ([`App::scroll_input`](crate::App::scroll_input) says how scroll input is routed).
    ///
    /// A handler on [`Axis::Horizontal`] or [`Axis::Vertical`] gets only scrolling whose delta
    /// is larger along that axis, and its delta is along it. A handler on [`Axis::Both`] gets
    /// all scrolling, with the delta along whichever axis is larger. A trackpad scroll that
    /// starts on `e` (its `f` returned true for [`AxisScroll::Begin`]) goes on to `e` until it
    /// ends, along the axis it started on; the results `f` gives for its `Update` and `End` are
    /// not asked. Scroll input is not a pan: it needs no [`on_pan`](Self::on_pan) beside it.
    ///
    /// One handler per element: a later call replaces the earlier handler and axis, which is
    /// dropped.
    pub fn on_scroll_input(
        &mut self,
        e: ElementId,
        axis: Axis,
        f: impl FnMut(AxisScroll) -> bool + 'static,
    ) {
        let mut handler: Option<ScrollInputHandler> = Some(Box::new(owned(f)));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.on_scroll_input, &mut handler);
            element.scroll_input_axis = axis;
        }
        drop(handler);
    }

    /// Tells accessibility services where `e`, an [`on_scroll_page`](Self::on_scroll_page)
    /// scroller, is scrolled: `f` gives `(offset, max)` in dp along its axis (vertical, or
    /// horizontal for a horizontal [`on_pan`](Self::on_pan)), the offset from 0 at the start
    /// to `max` at the end. The tree then carries the position, and offers a page back only
    /// when the offset is past the start and forward only when it is short of the end, so a
    /// service learns of an end before it tries. Without it both ways are offered.
    ///
    /// `f` is a binding: a change marks the accessibility tree (no relayout or repaint). An
    /// offset or max that is not finite counts as no position; the max is at least 0 and the
    /// offset is clamped to `0..=max`. One binding per element: a later call on `e` replaces
    /// the earlier binding, which never runs again.
    pub fn bind_scroll_position(&mut self, e: ElementId, f: impl Fn() -> (f32, f32) + 'static) {
        let tree = self.weak();
        self.rebind(
            e,
            |element| &mut element.scroll_position_binding,
            move || {
                effect(move || {
                    let position = f();
                    if let Some(tree) = tree.upgrade() {
                        tree.borrow_mut().set_scroll_position(e, position);
                    }
                });
            },
        );
    }

    /// A test of whether an element lies in `root`'s subtree (`root` included), by the
    /// element tree as it is when the test runs: on-top descendants count, an element removed
    /// since does not. It reads the tree for a moment only, so it may run in a binding or a
    /// handler; when the tree cannot be read then (the app is gone, or the tree is being
    /// changed) it gives false, so treat false as "not known to be inside".
    pub fn within(&self, root: ElementId) -> impl Fn(ElementId) -> bool + 'static {
        let tree = self.weak();
        move |e| {
            let Some(tree) = tree.upgrade() else {
                return false;
            };
            tree.try_borrow().is_ok_and(|tree| tree.within(e, root))
        }
    }

    /// A test of whether a shown [modal](crate::Semantics::modal) element holds the user back from `e`:
    /// true while the modal element that counts, the one drawn last, does not hold `e`. A modal
    /// element that is hidden or faded out, or that a covered screen holds, does not count. The
    /// framework keeps the keyboard and accessibility services inside the modal element by itself; a
    /// touch reaches what the modal element does not cover, so a control beside it asks here. By the
    /// element tree as it is when the test runs, which it walks: ask in a handler, not in a binding.
    /// False when the tree cannot be read then, as for [`BuildCx::within`].
    pub fn behind_modal(&self, e: ElementId) -> impl Fn() -> bool + 'static {
        let tree = self.weak();
        move || {
            tree.upgrade().is_some_and(|tree| {
                tree.try_borrow().is_ok_and(|tree| {
                    accessibility::modal_in_tree(&tree).is_some_and(|modal| !tree.within(e, modal))
                })
            })
        }
    }

    /// Adds an action on `e` for accessibility services, shown as a
    /// [`Role::Button`](crate::Role::Button) child of `e` with `e`'s bounds and the label
    /// `label` gives; activating it calls `f`. This is how a gesture-only action (a swipe) is
    /// reached without the gesture. It is no element, so keyboard focus
    /// ([`App::key_event`](crate::App::key_event)) does not stop on it: give what keyboard
    /// users need a control of its own. A host carries out a service's request to run it
    /// through [`App::accessibility_action`](crate::App::accessibility_action).
    ///
    /// `label` is a binding: it re-runs when what it reads changes, which marks the
    /// accessibility tree for a rebuild (no relayout or repaint). Each call adds one action,
    /// after the ones added before; they stay as long as `e`. While `label` gives an empty text
    /// the action is not in the tree, for one that is not always there to run.
    ///
    /// Call it where `e` was built (in `e`'s scope): an action stays as long as `e`, so adding
    /// one from a scope that rebuilds adds it again each time. Debug builds assert this.
    pub fn accessibility_action(
        &mut self,
        e: ElementId,
        label: impl Fn() -> String + 'static,
        mut f: impl FnMut() + 'static,
    ) {
        let mut f = owned(move |()| f());
        let mut run: Option<ActivateHandler> = Some(Box::new(move || f(())));
        let index = {
            let mut tree = self.tree.borrow_mut();
            let tree = &mut *tree;
            tree.elements.get_mut(e).map(|element| {
                debug_assert_eq!(
                    Scope::current(),
                    element.scope,
                    "accessibility_action outside the scope that built its element"
                );
                element.a11y_actions.push(A11yAction {
                    label: String::new(),
                    run: run.take(),
                });
                tree.a11y_dirty = true;
                element.a11y_actions.len() - 1
            })
        };
        // A refused handler is dropped with no borrow held.
        drop(run);
        let Some(index) = index else { return };
        let tree = self.weak();
        self.in_scope_of(e, move || {
            effect(move || {
                let label = label();
                if let Some(tree) = tree.upgrade() {
                    tree.borrow_mut().set_a11y_action_label(e, index, label);
                }
            });
        });
    }

    /// Marks `e` as a scroll container, or clears the mark with `false` (an element is not one
    /// by default). A press on an element below a scroll container shows
    /// (`on_press_change(true)`) only after 100 ms without a pan claiming the gesture, or at once
    /// on the `Up` of a quick tap (followed by `on_press_change(false)` and the tap), so scrolling
    /// never flashes highlights.
    pub fn set_scrollable(&mut self, e: ElementId, on: bool) {
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            element.scrollable = on;
        }
    }

    /// Marks `e` as pinned over its siblings, the content of a scroller, or clears the mark: the
    /// header of a section that stays at the top, say. It paints in its place, after the siblings
    /// made before it, and is read before them all: the accessibility tree and the focus order have
    /// it first.
    ///
    /// Going back, the keys pass over it while the scroller has more that way, so what lies above
    /// the content in view is reached first, and from inside it they go on out of the scroller.
    /// It shows without scrolling, so the focus in it reveals nothing.
    pub fn set_pinned(&mut self, e: ElementId, on: bool) {
        self.tree.borrow_mut().set_pinned(e, on);
    }

    /// Tells the keys that bars float over `e`, a scroller ([`on_scroll_page`](Self::on_scroll_page)
    /// or [`on_reveal`](Self::on_reveal)): `f` gives `(start, end)`, the dp of its viewport at
    /// the start of its scroll axis (the top, the left of a horizontal one) and at its end that
    /// lie under them ((0, 0) without a binding). Tab with nothing focused passes over each stop
    /// whose painted box, with the 16 dp a reveal keeps around it, reaches under the bar at the
    /// start (Shift+Tab: at the end), wholly or in part, unless the scroller is at that end; a
    /// focus group is one stop, judged by the member it is entered at. The insets of every
    /// scroller around a stop count. With no stop clear of the bars the first (last) one takes the
    /// focus. The insets change no other move of the focus. A value not finite or negative is 0, and
    /// insets that leave no room between them count as none.
    /// A scroller that tells no position ([`bind_scroll_position`](Self::bind_scroll_position))
    /// counts as at both ends, so its inset has no effect.
    /// `f` runs in an effect, so the value follows the signals it reads; nothing runs each frame.
    pub fn bind_content_inset(&mut self, e: ElementId, f: impl Fn() -> (f32, f32) + 'static) {
        let tree = self.weak();
        effect(move || {
            let inset = f();
            if let Some(tree) = tree.upgrade() {
                tree.borrow_mut().set_content_inset(e, inset);
            }
        });
    }

    /// `e` scrolls to show a rect of a focused descendant: `f(top, bottom)` gets the rect in
    /// `e`'s local dp along its scroll axis and scrolls as needed. The axis is that of `e`'s
    /// [`on_pan`](BuildCx::on_pan): x for [`Axis::Horizontal`], y otherwise. The rect is where
    /// the next paint puts it, `e`'s own transform included, so `0..e's length` is what shows.
    ///
    /// After each painted frame the app asks the nearest `on_reveal` ancestor of the focused
    /// field's editable ([`Env::focus`], [`TextInputConfig::editable`](crate::TextInputConfig)) to
    /// show the caret box plus 16 dp before and after it:
    /// - when the focus moves to the field,
    /// - after each change of its buffer (text or selection),
    /// - and when that ancestor gets shorter along its axis (the keyboard came up).
    ///
    /// Nothing else asks; in particular the user's own scrolling never does, so a reveal does
    /// not fight it. An editable that was not painted in that frame (culled by a clip) gives
    /// its whole box, from its last layout, and is asked about once more after the next paint.
    ///
    /// One handler per element: a later call replaces the earlier one.
    pub fn on_reveal(&mut self, e: ElementId, mut f: impl FnMut(f32, f32) + 'static) {
        let mut f = owned(move |(top, bottom)| f(top, bottom));
        let mut handler: Option<RevealHandler> = Some(Box::new(move |t, b| f((t, b))));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.on_reveal, &mut handler);
        }
        drop(handler);
    }

    /// Makes a reveal of the text input `e`'s caret (see [`BuildCx::on_reveal`]) reach
    /// `below()` dp further down than the caret plus 16 dp, for what the widget shows under the
    /// field, such as its error line. `below` is read, untracked, each time the reveal is
    /// worked out; a negative or non-finite value counts as 0. It does not ask for a reveal by
    /// itself. A reveal along a horizontal axis ignores it. One value per element: a later call
    /// replaces the earlier one. A removed `e` is ignored.
    pub fn bind_reveal_below(&mut self, e: ElementId, below: impl Fn() -> f32 + 'static) {
        let mut below: Option<RevealBelow> = Some(Rc::new(below));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.reveal_below, &mut below);
        }
        drop(below);
    }

    /// Children of `parent` rebuilt whenever `build` re-runs (it is an effect): `build` runs
    /// now and again after any signal it read changes, and its result replaces `parent`'s
    /// children. Elements from the previous run are disposed before the new ones are created
    /// (each run builds in the run's own scope), with their bindings, handlers and anything
    /// else the run created.
    ///
    /// `build` is tracked: every signal it reads directly rebuilds the whole list. Read the
    /// values a single child needs inside that child's bindings, or use
    /// [`BuildCx::bind_keyed_children`] to keep children across changes.
    ///
    /// The binding (and so the children) lives in `parent`'s scope, like the other bindings,
    /// whichever scope calls this: it goes with `parent`, not before. For a removed `parent`,
    /// nothing runs.
    ///
    /// One children binding per element: a later `bind_children` or
    /// [`bind_keyed_children`](BuildCx::bind_keyed_children) on `parent` replaces this one,
    /// which never runs again and whose children go once the new binding has built its own.
    pub fn bind_children(
        &mut self,
        parent: ElementId,
        mut build: impl FnMut(&mut BuildCx) -> Vec<ElementId> + 'static,
    ) {
        let tree = self.weak();
        let env = self.env;
        self.rebind(
            parent,
            |element| &mut element.children_binding,
            move || {
                effect(move || {
                    // A removed parent never comes back (ids are generational): stop building.
                    let Some(tree) = tree_holding(&tree, parent) else {
                        return;
                    };
                    let mut cx = BuildCx { tree: &tree, env };
                    let children = build(&mut cx);
                    cx.set_children(parent, &children);
                });
            },
        );
    }

    /// Keyed children: one child per key; children whose key stays are kept (their scope lives
    /// on), new keys build, gone keys dispose; order follows `keys`.
    ///
    /// `keys` is tracked (it re-runs when what it reads changes); each `build` runs untracked
    /// in the key's own scope, so a child's reads never rebuild the list. A reorder moves the
    /// kept children without building them again. When a key appears more than once, its first
    /// occurrence is used and the others are ignored. A run that gives the same rows in the
    /// same order leaves `parent` untouched (no relayout), so `parent`'s children belong to
    /// this call: do not set them elsewhere too.
    ///
    /// A `build` that panics has its key's scope disposed (with whatever it built), and the
    /// panic propagates to the flush; the key is built again on the next run.
    ///
    /// The rows live in `parent`'s scope, like the other bindings, whichever scope calls this:
    /// they go with `parent`, not before. For a removed `parent`, nothing runs.
    ///
    /// One children binding per element: a later `bind_keyed_children` or
    /// [`bind_children`](BuildCx::bind_children) on `parent` replaces this one, which never runs
    /// again and whose rows go once the new binding has built its own.
    pub fn bind_keyed_children<K: Eq + Hash + Clone + 'static>(
        &mut self,
        parent: ElementId,
        keys: impl Fn() -> Vec<K> + 'static,
        mut build: impl FnMut(&mut BuildCx, &K) -> ElementId + 'static,
    ) {
        let tree = self.weak();
        let env = self.env;
        self.rebind(
            parent,
            |element| &mut element.children_binding,
            move || {
                // The binding's own scope, inside `parent`'s: it owns the keys' scopes and the
                // effect, so the rows go with `parent`, or with a later binding.
                let Some(scope) = Scope::current() else {
                    return;
                };
                let mut rows = KeyedRows::new(scope, parent);
                effect(move || {
                    let keys = keys();
                    if let Some(tree) = tree_holding(&tree, parent) {
                        rows.follow(&mut BuildCx { tree: &tree, env }, keys, &mut build);
                    }
                });
            },
        );
    }

    /// `e`'s layout frame in dp (relative to its parent's border box, as
    /// [`App::layout_of`](crate::App::layout_of)), as a signal. It holds the frame of the last
    /// layout (zeros before the first) and is written after each layout that moves `e` by more
    /// than a thousandth of a dp, before the frame is painted; the effects it drives run then,
    /// and when they change the layout it is laid out again (at most 3 rounds per frame, see
    /// [`FrameOutput::effects_capped`](crate::FrameOutput::effects_capped)).
    ///
    /// Layout feedback settles best within the 3 rounds of one frame. Effects that still move
    /// the layout then are cut off, the frame reports it, and the next frame goes on from
    /// there, for at most 8 frames in a row: feedback that never settles (a size bound to
    /// itself) rests after them, with this signal at an older frame than the last layout's.
    ///
    /// One signal per element, made on the first call in `e`'s scope and disposed with `e`, so
    /// read it only from `e`'s scope or a scope below it: anything that outlives `e` would read
    /// a disposed signal. For a removed `e`, or one without a live scope, it is a new signal in
    /// the current scope that never changes.
    pub fn frame_signal(&mut self, e: ElementId) -> Signal<LayoutFrame> {
        let found = {
            let tree = self.tree.borrow();
            tree.elements
                .get(e)
                .map(|el| (el.frame_signal, tree.layout.frame(el.node)))
        };
        let frame = match found {
            Some((Some(existing), _)) => return existing,
            Some((None, frame)) => frame,
            None => return signal(LayoutFrame::default()),
        };
        let scope = self.tree.borrow().elements.get(e).and_then(|el| el.scope);
        let Some(scope) = scope.filter(|s| s.is_alive()) else {
            // No live scope to own it: a signal that never changes, kept off `e` so that no
            // signal outliving `e` is ever written.
            return signal(frame);
        };
        let s = scope.run(|| signal(frame));
        let mut tree = self.tree.borrow_mut();
        if let Some(el) = tree.elements.get_mut(e) {
            el.frame_signal = Some(s);
            tree.framed.push(e);
        }
        s
    }

    /// The values the platform sets ([`Env`]): read them inside a binding to follow them.
    pub fn env(&self) -> Env {
        self.env
    }
}
