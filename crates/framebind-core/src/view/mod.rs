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
use crate::capture_hiding::CaptureHiding;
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

/// Something that builds a part of the element tree, once. Later changes reach only the bindings
/// that read the changed signal.
///
/// A `Box<dyn View>` is a view too, for code that picks a view at run time.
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
    /// Builds this part of the tree and returns its root element. Runs once.
    fn build(self, cx: &mut BuildCx) -> ElementId;
}

/// Seals [`View`]: the trait is public inside this private module, so no other crate can name or
/// implement it.
///
/// The two examples keep it sealed. The first compiles if the trait is exported from the crate
/// root, the second if the modules become public.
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

    /// Lets a `Box<dyn View>` build: `View::build` takes the view by value, which a trait object
    /// cannot.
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

/// Values the platform sets through the [`App`](crate::App). Read them inside a binding to follow
/// changes. At start each has its default until the host sets it.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Env {
    /// Whether widgets paint a dark theme: the app's [`Env::dark_override`], or else the platform's
    /// [`Env::system_dark`].
    ///
    /// A direct write stands only until one of the two leaves its start value. After that the next
    /// flush undoes it.
    pub dark: Signal<bool>,
    /// The platform's dark setting, false at start.
    pub system_dark: Signal<bool>,
    /// The app's own theme choice, `None` to follow the system. The app writes it, for example from
    /// a theme switch.
    pub dark_override: Signal<Option<bool>>,
    /// The space the system bars and the keyboard cover on each side, in dp. The app keeps its
    /// content inside. Finite and not negative.
    pub safe_area: Signal<Edges>,
    /// The height the soft keyboard covers, in dp from the window's bottom edge, or 0 while none is
    /// shown. It includes what lies under the keyboard, such as a navigation bar.
    ///
    /// [`Env::safe_area`] includes the keyboard too. This value is for a layout that changes while
    /// the keyboard is up. Finite and not negative.
    pub keyboard_inset: Signal<f32>,
    /// Whether emoji draw in colour. `None` until the platform has drawn one, false when one was
    /// left blank for want of a colour and an outline glyph.
    pub color_emoji: Signal<Option<bool>>,
    /// Whether the app should use less power: the battery saver is on, or the device has little
    /// memory. Widgets then animate at a lower rate or not at all, and show the same content.
    pub power_saving: Signal<bool>,
    /// Whether widgets reduce animations: the app's [`Env::reduce_motion_override`], or else the
    /// platform's [`Env::system_reduce_motion`]. Read it untracked where an animation starts. A
    /// direct write is undone as for [`Env::dark`].
    pub reduce_motion: Signal<bool>,
    /// The platform's reduce-motion setting, false at start. On Android it is true for an animator
    /// duration scale of 0.
    pub system_reduce_motion: Signal<bool>,
    /// The app's own reduce-motion choice, `None` to follow the system.
    pub reduce_motion_override: Signal<Option<bool>>,
    /// How tinted a look draws its glass: the app's [`Env::glass_level_override`], or else
    /// [`GlassLevel::DEFAULT`]. A direct write is undone at the next flush.
    pub glass_level: Signal<GlassLevel>,
    /// The app's own glass level, `None` for the default. The app writes it, for example from a
    /// settings slider through [`GlassLevel::from_fraction`].
    pub glass_level_override: Signal<Option<GlassLevel>>,
    /// The glass the app chose for its look's see-through surfaces. The app writes it, never a
    /// host.
    pub glass_material: Signal<GlassMaterial>,
    /// Whether the user asked the system for opaque surfaces. A look then draws no see-through
    /// surface.
    pub reduce_transparency: Signal<bool>,
    /// Whether the user asked the system for stronger contrast. A look then uses stronger borders
    /// and text colours.
    pub increase_contrast: Signal<bool>,
    /// Whether the window is the frontmost one, true at start. Only set on desktop systems that
    /// draw inactive windows differently. A look then draws its glass without the lens and the
    /// light.
    ///
    /// A sheet or a panel over the window leaves it true ([`Env::window_focused`]), and it does not
    /// tell the app's lifecycle ([`Env::lifecycle`]).
    pub window_active: Signal<bool>,
    /// The state of a window whose frame the app draws, on a desktop. A header bar shows while
    /// [`WindowFrame::app_draws_frame`] is true and fills the top of [`Env::safe_area`].
    pub window_frame: Signal<WindowFrame>,
    /// Whether the window has the keyboard, true at start. On a Mac this is the key window. Only
    /// set on desktop systems that draw the controls of a window without the keyboard differently.
    ///
    /// An [active](Env::window_active) window loses it to a sheet or a panel. An inactive window
    /// has no keyboard whatever this says, so read both.
    pub window_focused: Signal<bool>,
    /// Whether the platform blurs what lies behind a surface, true at start. When false, a look
    /// draws opaque surfaces in place of its glass.
    ///
    /// The framework's own hosts never set it. The framework's glass blurs inside the app's own
    /// frame, so Android's `WindowManager.isCrossWindowBlurEnabled` does not apply to it.
    pub backdrop_blur_available: Signal<bool>,
    /// Whether the platform accepts the copy of a shown secret, true at start. Where other programs
    /// can keep what is copied (a Mac, GNOME on Linux), or the system has no mark for a sensitive
    /// copy (Android 11 and 12), the host drops such a copy and widgets offer none.
    pub secret_copies: Signal<bool>,
    /// Whether the system says that the screen is recorded, mirrored or shared. Set on the iPhone.
    /// It can come late or miss a capture, and a screenshot is never announced.
    pub screen_captured: Signal<bool>,
    /// Whether secrets are hidden now, because the screen is captured. What is marked with
    /// [`BuildCx::mark_secret`] and sensitive text are drawn as a solid shape. A widget that
    /// reveals a secret masks it and refuses to reveal it.
    ///
    /// Marked elements show again when the capture ends. An app that shows a secret on demand
    /// should close it when this turns true.
    pub secrets_hidden: Signal<bool>,
    /// What the app hides while the screen is captured. The app writes it, for example from a
    /// setting, and never a host. It starts with `AppConfig::hide_in_capture`.
    ///
    /// Only an iPhone uses it. Android and Windows keep the window out of a capture whatever it
    /// says, and a native Mac and Linux hide nothing.
    ///
    /// A stricter choice holds from the next frame on, also while a capture runs. From
    /// [`CaptureHiding::App`] to [`CaptureHiding::Secrets`] the cover goes at once.
    /// [`CaptureHiding::Nothing`], chosen while a capture hides something, holds only once the
    /// capture has ended, and hides the secrets until then: somebody who sees the screen could have
    /// asked the user for it. A capture that runs when the app is opened counts as one that hides
    /// something, unless `AppConfig::hide_in_capture` started with `Nothing`.
    /// [`Env::secrets_hidden`] tells which holds.
    ///
    /// The choice of the user is known only once the app has read its settings. Start with the
    /// strictest choice your app offers, and write the user's when it is read.
    ///
    /// ```
    /// use framebind_core::{BuildCx, CaptureHiding};
    ///
    /// /// The user turned "Hide the whole app while the screen is recorded" on or off.
    /// fn hide_the_app(cx: &BuildCx, on: bool) {
    ///     let hiding = if on { CaptureHiding::App } else { CaptureHiding::Secrets };
    ///     cx.env().hide_in_capture.set(hiding);
    /// }
    /// ```
    ///
    /// It is a signal of the UI thread, so nothing outside the app's Rust code can write it. A
    /// dependency's widget can.
    ///
    /// ```compile_fail,E0277
    /// fn leaves_the_ui_thread(env: framebind_core::Env) {
    ///     std::thread::spawn(move || drop(env.hide_in_capture));
    /// }
    /// ```
    pub hide_in_capture: Signal<CaptureHiding>,
    /// Whether a text field shows a handle under its caret after a tap, true at start. False on an
    /// iPhone and a Mac. The two handles of a selection show either way.
    pub caret_handle: Signal<bool>,
    /// How close together a look sets its controls.
    pub density: Signal<Density>,
    /// How a scroll view's fling moves. Read at each release.
    /// [`App::set_fling_config`](crate::App::set_fling_config) checks its limits, but a direct
    /// write is not checked, so read them through [`FlingConfig::checked`].
    pub fling: Signal<FlingConfig>,
    /// The platform's frame statistics line, set only while [`Env::show_frame_stats`] is true.
    pub frame_stats: Signal<String>,
    /// The latest frame times and scene cost, at most once a second. Set only while
    /// [`Env::show_frame_stats`] is true, the app asked for reports
    /// (`RendererConfig::with_frame_report`) and the renderer can make them.
    ///
    /// The numbers do not describe one frame. Each thread gives the latest it has, and the GPU's is
    /// older than the others.
    pub frame_report: Signal<Option<FrameReport>>,
    /// Whether the app shows [`Env::frame_stats`] and [`Env::frame_report`], false at start. A
    /// debug overlay sets it to true. Until then the platform sends neither.
    pub show_frame_stats: Signal<bool>,
    /// Physical px per dp, in 0.25..=16.
    pub scale: Signal<f32>,
    /// The window's size in dp. It is 0 by 0 while the root view is built, so a view that picks a
    /// form by the width builds its narrow form first.
    pub window_size: Signal<WindowSize>,
    /// The user's text size setting, in 0.5..=3. The app already applies it to text. Read it only
    /// to adapt other things to large text.
    pub font_scale: Signal<f32>,
    /// The focused element, or `None`. A text field sets it to its own element in its tap handler
    /// and clears it to give the focus up. It goes back to `None` when the element is removed or
    /// detached.
    ///
    /// The keyboard follows it. After every flush the app starts input for a newly focused
    /// [`text_input`](BuildCx::text_input), and hides the keyboard when the focus is elsewhere.
    pub focus: Signal<Option<ElementId>>,
    /// Whether the app is in the foreground, true at start. Widgets use it to hide what should not
    /// stay on screen in the background.
    pub foreground: Signal<bool>,
    /// The app's lifecycle: `Background` while [`Env::foreground`] is false, else `Active` or
    /// `Inactive`. Both change in the same flush.
    pub lifecycle: Signal<Lifecycle>,
    /// The device's language and region, or [`Locale::UNDETERMINED`] when the host gave none.
    pub locale: Signal<Locale>,
    /// The platform's accent colour, or `None` when it has none. A look uses it only when the app
    /// passes it on (`framebind-widgets`: `look.with_accent(accent.into())`). A direct write is not
    /// checked.
    pub system_accent: Signal<Option<SystemAccent>>,
    /// The element the user last pressed, or `None` for a press on nothing. It is the nearest one
    /// with a tap or press handler, or else the innermost one hit. A secondary button's press, an
    /// accessibility click and a page of a scroller count too.
    ///
    /// It is written on every press, also with an equal value, so a binding that reads it runs each
    /// time. It may name a removed element. A widget learns from it that the user acted elsewhere
    /// (see [`BuildCx::within`]).
    pub press: Signal<Option<ElementId>>,
    /// Whether the user last acted with a finger or a pen. False after a mouse's press and after a
    /// hardware key. Written before [`Env::press`] and before the handlers of the press. At start
    /// and after a change of [`Env::density`] it follows the density.
    ///
    /// A widget uses it to show touch tools, such as selection handles, only to a finger. It does
    /// not describe the pointer that hovers now. Android reports a trackpad as a finger.
    pub touch_input: Signal<bool>,
}

/// Creates elements in the current scope and binds their properties.
///
/// An element and its bindings end with the scope that created it.
///
/// Each call of an event handler runs in a fresh scope below the one the handler was registered in,
/// disposed before the next call. A signal, an effect or a [`ticker`](crate::ticker) made in a call
/// therefore lives until the next call, which for a pan is the next event. Keep state that must
/// last in the registering scope. An [`after`](crate::after) timer belongs to the registering
/// scope. A handler whose scope was disposed is not called.
pub struct BuildCx<'a> {
    pub(crate) tree: &'a Rc<RefCell<Tree>>,
    pub(crate) env: Env,
}

impl fmt::Debug for BuildCx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BuildCx").finish_non_exhaustive()
    }
}

/// Runs each call of `f` in a fresh scope (see [`CallScopes`]). Once the current scope is disposed,
/// `f` is skipped and the call returns `R::default()`.
pub(crate) fn owned<A, R: Default>(
    mut f: impl FnMut(A) -> R + 'static,
) -> impl FnMut(A) -> R + 'static {
    let mut calls = CallScopes::new();
    move |a| calls.run(|| f(a)).unwrap_or_default()
}

// The writes are functions of their own, so that they are compiled once and not for every binding.
#[inline(never)]
fn write_layout(tree: &Weak<RefCell<Tree>>, e: ElementId, style: LayoutStyle) {
    if let Some(tree) = tree.upgrade() {
        tree.borrow_mut().set_layout(e, style);
    }
}

#[inline(never)]
fn write_visual(tree: &Weak<RefCell<Tree>>, e: ElementId, visual: Visual) {
    if let Some(tree) = tree.upgrade() {
        tree.borrow_mut().set_visual(e, visual);
    }
}

#[inline(never)]
fn write_transform(tree: &Weak<RefCell<Tree>>, e: ElementId, transform: Transform) {
    if let Some(tree) = tree.upgrade() {
        tree.borrow_mut().set_transform(e, transform);
    }
}

#[inline(never)]
fn write_semantics(tree: &Weak<RefCell<Tree>>, e: ElementId, semantics: Semantics) {
    if let Some(tree) = tree.upgrade() {
        tree.borrow_mut().set_semantics(e, semantics);
    }
}

/// The tree while `e` is in it.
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
            // `on_cleanup` would never run, so the element goes at once.
            let removed = self.tree.borrow_mut().remove(id);
            drop(removed);
            return id;
        }
        let tree = self.weak();
        on_cleanup(move || {
            if let Some(tree) = tree.upgrade() {
                let removed = tree.borrow_mut().remove(id);
                // Dropped with no borrow held: handlers may own values with a `Drop`.
                drop(removed);
            }
        });
        id
    }

    /// Runs `f`, which creates a binding, in `e`'s scope. Does nothing when `e` was removed.
    pub(crate) fn in_scope_of(&self, e: ElementId, f: impl FnOnce()) {
        let Some(scope) = self.live_scope_of(e) else {
            return;
        };
        let _entered = scope.map(Scope::enter);
        f();
    }

    /// `e`'s scope: `Some(None)` for an element built in no scope, `None` when `e` or its scope is
    /// gone. Not generic, so it is compiled once.
    #[inline(never)]
    fn live_scope_of(&self, e: ElementId) -> Option<Option<Scope>> {
        let scope = self.tree.borrow().elements.get(e)?.scope;
        scope.is_none_or(Scope::is_alive).then_some(scope)
    }

    /// A plain box.
    pub fn element(&mut self) -> ElementId {
        self.create(None)
    }

    /// A text leaf. `style` gives the text style, with its size in dp, and the colour. A change of
    /// the content or the style lays it out again, a change of the colour only repaints. It keeps
    /// no children.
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

    /// An element that draws itself with `paint`, such as a chart or a spinner. `style` gives its
    /// layout. It keeps no children, and the other bindings and the handlers work as on any
    /// element.
    ///
    /// `paint` draws through a [`Painter`] in the element's own dp, clipped to its box. It runs
    /// every time the element is painted, and a change to a signal it read asks for a repaint
    /// without a relayout. Resolve theme colours inside it, so that a theme switch repaints the
    /// canvas.
    ///
    /// `paint` may only read. It must not create or set signals or register cleanups, and debug
    /// builds panic if it does. What it reads must live as long as the element, as for
    /// [`bind_semantics`](Self::bind_semantics). An [`Editable`](crate::Editable) query panics
    /// there, and a [`within`](Self::within) test gives false.
    ///
    /// It is a [`Role::Group`](crate::Role::Group) with no content for accessibility services. Give
    /// a chart an [`Role::Image`](crate::Role::Image) with a label through
    /// [`bind_semantics`](Self::bind_semantics), and hide a decoration.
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
        // In a scope below the element's, so that the debug check in `paint` sees the element's
        // scope outlive the tracker.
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

    /// A square element of `size` dp that shows `icon` in `color`. A change of colour only
    /// repaints. Resolve theme colours inside `color`, so that a theme switch recolours the icon.
    ///
    /// The icon fills the shorter side of the content box, centred. A
    /// [`bind_layout`](Self::bind_layout) replaces the element's style, which does not shrink. A
    /// width or height left on auto is `size` plus the padding, so padding alone gives a larger
    /// touch target.
    ///
    /// A size that is not finite or positive draws nothing. An icon that is too big for the glyph
    /// atlas or malformed draws nothing and raises one [warning](crate::App::take_warnings). It
    /// keeps no children.
    ///
    /// It has no accessibility role of its own. Give it [`bind_semantics`](Self::bind_semantics)
    /// with [`Role::Image`](crate::Role::Image) and a label if it means something.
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

    /// Replaces `parent`'s children, in paint order. Dead ids, duplicates, `parent` itself and its
    /// ancestors are ignored. A child that had another parent is moved.
    pub fn set_children(&mut self, parent: ElementId, children: &[ElementId]) {
        self.tree.borrow_mut().set_children(parent, children);
    }

    /// Binds `e`'s layout style. `f` runs again when what it reads changes. Each run writes the
    /// whole [`LayoutStyle`]. A later call replaces the binding.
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

    /// Binds `e`'s visual. `f` runs again when what it reads changes, and a change repaints without
    /// a relayout.
    ///
    /// Each run writes the whole [`Visual`], and a later call replaces the binding, so put every
    /// visual property of an element in one binding.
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

    /// Binds the paint transform of `e`'s children, a [`Transform::translate`] in dp or a
    /// [`Transform::scale`]. `e`'s own box stays put. A change repaints without a relayout, so
    /// layout frames do not move.
    ///
    /// The children are hit where they are drawn, and their handlers get positions in their own dp.
    /// With [`Visual::clip`] on `e` this is a scroll viewport. A descendant whose box lies wholly
    /// outside the clip is not painted or hit, and neither is its subtree.
    ///
    /// Values are clamped: a translation to ±[`MAX_DP`](crate::MAX_DP), a scale to between
    /// [`MIN_TRANSFORM_SCALE`](crate::MIN_TRANSFORM_SCALE) and
    /// [`MAX_TRANSFORM_SCALE`](crate::MAX_TRANSFORM_SCALE), a pivot to 0..=1. NaN becomes 0, 1 and
    /// 0.5. A scale of 0 paints none of the subtree.
    ///
    /// A later call replaces the binding.
    pub fn bind_transform(&mut self, e: ElementId, f: impl Fn() -> Transform + 'static) {
        let tree = self.weak();
        self.rebind(
            e,
            |element| &mut element.rare.transform_binding,
            move || {
                effect(move || {
                    let t = f();
                    write_transform(&tree, e, t);
                });
            },
        );
    }

    /// [`BuildCx::bind_hit_outset`] with a constant, without an effect.
    pub fn set_hit_outset(&mut self, e: ElementId, outset: Edges) {
        self.tree.borrow_mut().set_hit_outset(e, outset);
    }

    /// Makes a touch reach `e` up to the outset `f` gives past its box on each side, for a tap area
    /// larger than what `e` draws. It changes neither the layout nor the accessibility bounds.
    /// Sides are in laid-out dp and scale with `e`. A side that is negative or not finite becomes
    /// 0.
    ///
    /// An outset takes a point only from the own box of an ancestor. The box of any other element
    /// wins over it, and between two outsets the nearer box wins. A button floating over a list
    /// therefore gets no extra area over the rows. An outset never reaches past a clipping
    /// ancestor, and a pass-through element has none. Hover and wheel input follow the same rule.
    ///
    /// A handler such as [`BuildCx::on_tap_at`] can then get a point outside `e`'s box. Clamp it
    /// before turning it into an index.
    ///
    /// A change takes effect at the next frame. A later call replaces the binding.
    pub fn bind_hit_outset(&mut self, e: ElementId, f: impl Fn() -> Edges + 'static) {
        let tree = self.weak();
        self.rebind(
            e,
            |element| &mut element.rare.hit_outset_binding,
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

    /// [`BuildCx::bind_pass_through`] with a constant, without an effect.
    pub fn set_pass_through(&mut self, e: ElementId, through: bool) {
        self.tree.borrow_mut().set_pass_through(e, through);
    }

    /// Lets input pass through `e`'s own box to what is painted below it while `f` gives true. Its
    /// descendants are hit as usual, and painting does not change. A change takes effect at once,
    /// before the next frame.
    ///
    /// A later call replaces the binding. [`BuildCx::set_pass_through`] does not: the next run of
    /// `f` overwrites its value.
    pub fn bind_pass_through(&mut self, e: ElementId, f: impl Fn() -> bool + 'static) {
        let tree = self.weak();
        self.rebind(
            e,
            |element| &mut element.rare.pass_through_binding,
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

    /// Makes `f` the back handler. [`App::back`](crate::App::back) calls it with each back event.
    /// `f` returns true when it handled the event. On false the platform acts, and on Android the
    /// app leaves.
    ///
    /// `enabled` tells the platform whether a back would be handled now
    /// ([`App::can_go_back`](crate::App::can_go_back)). `f` gets every event whatever `enabled`
    /// says.
    ///
    /// Only the handler registered last on a live element is active. When its element is removed,
    /// the one before it takes over. Nested navigators are not supported: an inner one would hide
    /// the outer one.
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
                std::mem::swap(&mut element.rare.on_back, &mut handler);
                element.rare.back_enabled = Some(enabled);
                tree.register_back_target(e);
            }
        }
        drop(handler);
    }

    /// Calls `f` when a touch goes down on `e` or an element below it, before any press shows. When
    /// `f` returns true, the gesture presses, taps and long-presses nothing, but a pan may still
    /// claim it. A scroll view stops a fling this way without tapping the row under the finger.
    ///
    /// Every `on_down` on the touched path is called, innermost first. A later call replaces the
    /// handler, and that of [`on_down_and_end`](BuildCx::on_down_and_end).
    pub fn on_down(&mut self, e: ElementId, mut f: impl FnMut() -> bool + 'static) {
        let mut f = owned(move |()| f());
        let handler: DownHandler = Box::new(move |call| call == DownCall::Down && f(()));
        self.set_handler(e, handler, |el| &mut el.rare.on_down);
    }

    /// [`on_down`](BuildCx::on_down) with `down`. Also calls `end` when a touch that `down`
    /// swallowed ends without `e`'s own pan taking it: at its `Up` or `Cancel`, or when another
    /// element's pan claims it.
    ///
    /// A touch that `e`'s own pan claims goes on as that pan's events instead. If the end of a
    /// touch was lost, the next `Down` runs `down` first and then ends the old touch.
    /// [`BuildCx::bind_enabled`] does not gate the handlers. A later call of this or of `on_down`
    /// replaces both.
    pub fn on_down_and_end(
        &mut self,
        e: ElementId,
        mut down: impl FnMut() -> bool + 'static,
        mut end: impl FnMut() + 'static,
    ) {
        let mut down = owned(move |()| down());
        let mut end = owned(move |()| end());
        let handler: DownHandler = Box::new(move |call| match call {
            DownCall::Down => down(()),
            DownCall::End => {
                end(());
                false
            }
        });
        self.set_handler(e, handler, |el| &mut el.rare.on_down);
    }

    /// Puts `handler` in `e`'s `slot`. The replaced or refused handler drops with no borrow held.
    fn set_handler<H>(
        &mut self,
        e: ElementId,
        handler: H,
        slot: fn(&mut Element) -> &mut Option<H>,
    ) {
        let mut handler = Some(handler);
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(slot(element), &mut handler);
        }
        drop(handler);
    }

    /// [`BuildCx::set_handler`] for a handler that changes what the accessibility tree offers.
    fn set_a11y_handler<H>(
        &mut self,
        e: ElementId,
        handler: H,
        slot: fn(&mut Element) -> &mut Option<H>,
    ) {
        {
            let mut tree = self.tree.borrow_mut();
            let found = tree.elements.contains(e);
            tree.a11y_dirty |= found;
        }
        self.set_handler(e, handler, slot);
    }

    /// Calls `f(true)` when a mouse or trackpad pointer that is not pressed enters `e`, and
    /// `f(false)` when it leaves ([`App::hover`](crate::App::hover)). Only the nearest element
    /// under the pointer with a hover handler is hovered, so a child with a handler takes the hover
    /// from its parent.
    ///
    /// A touch never hovers. A hover changes neither the focus nor [`Env::press`], and ignores the
    /// element's [enabled value](BuildCx::bind_enabled). An element removed while hovered gets no
    /// call.
    ///
    /// A later call replaces the handler.
    pub fn on_hover_change(&mut self, e: ElementId, f: impl FnMut(bool) + 'static) {
        let handler: HoverHandler = Box::new(owned(f));
        self.set_handler(e, handler, |el| &mut el.rare.on_hover_change);
    }

    /// Sets the cursor shown while the pointer is over `e` or a descendant that sets none
    /// ([`App::cursor`](crate::App::cursor)). [`Cursor::Default`] overrides an ancestor's.
    pub fn set_cursor(&mut self, e: ElementId, cursor: Cursor) {
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            element.cursor = Some(cursor);
        }
    }

    /// Calls `f` for a tap on `e`: a press that ends within the touch slop and that no pan, long
    /// press or [double tap](BuildCx::on_double_tap_at) took.
    ///
    /// A later call replaces the handler.
    pub fn on_tap(&mut self, e: ElementId, mut f: impl FnMut() + 'static) {
        let mut f = owned(move |()| f());
        let handler: TapHandler = Box::new(move || f(()));
        // It may make a button of `e` (see `BuildCx::bind_semantics`).
        self.set_a11y_handler(e, handler, |el| &mut el.rare.on_tap);
    }

    /// [`on_tap`](BuildCx::on_tap) with the point where the pointer went down, in `e`'s local dp.
    /// Both may be set, and `on_tap` fires first.
    ///
    /// A later call replaces the handler.
    pub fn on_tap_at(&mut self, e: ElementId, f: impl FnMut(f32, f32) + 'static) {
        self.set_point_handler(e, f, |el| &mut el.rare.on_tap_at);
    }

    /// Calls `f` for a double tap on `e`: a second tap that goes down within 300 ms and 100 dp of
    /// the first. `f` gets where the second tap went down, in `e`'s local dp.
    ///
    /// The first tap fires `on_tap` and `on_tap_at` at once. The second fires `f` instead of them.
    /// A third starts a new pair.
    ///
    /// A later call replaces the handler.
    pub fn on_double_tap_at(&mut self, e: ElementId, f: impl FnMut(f32, f32) + 'static) {
        self.set_point_handler(e, f, |el| &mut el.rare.on_double_tap_at);
    }

    /// [`on_long_press`](BuildCx::on_long_press) with the point where the pointer went down, in
    /// `e`'s local dp. Both may be set, and `on_long_press` fires first.
    ///
    /// A later call replaces the handler.
    pub fn on_long_press_at(&mut self, e: ElementId, f: impl FnMut(f32, f32) + 'static) {
        self.set_point_handler(e, f, |el| &mut el.rare.on_long_press_at);
    }

    /// Calls `f` with the pointer's moves after a long press on `e` won the gesture, for example to
    /// extend a text selection. `e` also needs [`on_long_press`](BuildCx::on_long_press) or
    /// [`on_long_press_at`](BuildCx::on_long_press_at).
    ///
    /// `f` gets a [`PanPhase::Update`](crate::PanPhase::Update) per move, then `End` or `Cancel`,
    /// but no `Start`. No pan claims the gesture, so the drag does not scroll an ancestor. If `e`
    /// is removed during the drag, no further call comes.
    ///
    /// A later call replaces the handler.
    pub fn on_long_press_drag(&mut self, e: ElementId, f: impl FnMut(PanEvent) + 'static) {
        let handler: PanHandler = Box::new(owned(f));
        self.set_handler(e, handler, |el| &mut el.rare.on_long_press_drag);
    }

    fn set_point_handler(
        &mut self,
        e: ElementId,
        mut f: impl FnMut(f32, f32) + 'static,
        slot: fn(&mut Element) -> &mut Option<PointHandler>,
    ) {
        let mut f = owned(move |(x, y)| f(x, y));
        let handler: PointHandler = Box::new(move |x, y| f((x, y)));
        // A tap handler may make a button of `e`. The others only cost a rebuild.
        self.set_a11y_handler(e, handler, slot);
    }

    /// Calls `f(true)` when a press on `e` starts and `f(false)` when it ends: lifted, moved beyond
    /// the slop, cancelled, or lost to a pan or a long press. Inside a
    /// [`scrollable`](BuildCx::set_scrollable) element the start comes 100 ms late.
    ///
    /// A press on an element without handlers goes to its nearest ancestor that has one. A later
    /// call replaces the handler.
    pub fn on_press_change(&mut self, e: ElementId, f: impl FnMut(bool) + 'static) {
        let handler: PressHandler = Box::new(owned(f));
        self.set_a11y_handler(e, handler, |el| &mut el.rare.on_press);
    }

    /// Calls `f` when a press on `e` or an element below it stays within the touch slop for 500 ms.
    /// No tap or pan follows then. The innermost element with such a handler wins.
    ///
    /// A later call replaces the handler.
    pub fn on_long_press(&mut self, e: ElementId, mut f: impl FnMut() + 'static) {
        let mut f = owned(move |()| f());
        let handler: LongPressHandler = Box::new(move || f(()));
        self.set_handler(e, handler, |el| &mut el.rare.on_long_press);
    }

    /// Calls `f` with the steps of a drag on `e` or an element below it along `axis`.
    ///
    /// The pan claims the gesture once the pointer has moved more than 8 dp along `axis`, and more
    /// along it than across it, unless a pan on an element nearer the pointer claims first. `f`
    /// then gets [`PanPhase::Start`](crate::PanPhase::Start), an `Update` per move, and `End` or
    /// `Cancel`. The press ends without a tap. If `e` is removed during its pan, no further call
    /// comes.
    ///
    /// A later call replaces the handler and the axis.
    pub fn on_pan(&mut self, e: ElementId, axis: Axis, f: impl FnMut(PanEvent) + 'static) {
        let mut handler: Option<PanHandler> = Some(Box::new(owned(f)));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.rare.on_pan, &mut handler);
            element.rare.pan_axis = axis;
        }
        drop(handler);
    }

    /// Paints `e` and its subtree above the whole tree, for handles and menus, and without its
    /// ancestors' clips. Only its nearest clipping scroller still cuts it (a
    /// [`scrollable`](BuildCx::set_scrollable) ancestor with [`Visual::clip`]), so a field's
    /// handles never show outside the scroll view the field is in.
    ///
    /// It keeps its place in the layout and its ancestors' opacity and transforms, and is hit where
    /// it is drawn, before anything below it. It is not painted inside a culled ancestor. `false`
    /// also ends a [window cover](BuildCx::set_covers_window). Repaints without a relayout.
    pub fn set_on_top(&mut self, e: ElementId, on_top: bool) {
        self.tree.borrow_mut().set_on_top(e, on_top);
    }

    /// Paints `e` and its subtree [on top](BuildCx::set_on_top) from the window's top-left corner,
    /// so that a dialog's scrim reaches the window's edges from inside a padded or scrolled page.
    /// No clip and no ancestor's transform applies, but their opacity does. It is hit where it is
    /// drawn.
    ///
    /// Its layout is still inside its parent, so size it from [`Env::window_size`] with
    /// [`Position::Absolute`](crate::Position::Absolute) and not in percent. It is not painted
    /// inside a culled ancestor. `false` also ends the on-top painting. Repaints without a
    /// relayout.
    pub fn set_covers_window(&mut self, e: ElementId, covers: bool) {
        self.tree.borrow_mut().set_covers_window(e, covers);
    }

    /// Binds what `e` tells accessibility services. A change updates the accessibility tree without
    /// a relayout or a repaint.
    ///
    /// A binding replaces all of an element's defaults. By default a [`text`](BuildCx::text)
    /// element is a [`Role::Label`](crate::Role::Label) with its content as the value, an element
    /// with a tap or press handler is a [`Role::Button`](crate::Role::Button) named by its
    /// descendants, and anything else is a [`Role::Group`](crate::Role::Group).
    ///
    /// A later call replaces the binding, so a caller can rename or hide an element that a widget
    /// has bound.
    ///
    /// The binding lives as long as `e`, so what `f` reads must live that long too. A signal from a
    /// scope below `e`'s, such as a handler's call, may be disposed while `e` stays, and the next
    /// run would panic. Debug builds check this on every run and panic with "a semantics binding
    /// read a signal that its element outlives".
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

    /// Runs `bind` in a new scope inside `e`'s, keeps that scope in `slot` and disposes the one it
    /// replaces. The old scope is disposed after the new binding's first run. Does nothing for a
    /// removed `e`.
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

    /// A new scope inside `e`'s, or `None` when `e` was removed. Not generic, so it is compiled
    /// once.
    #[inline(never)]
    fn scope_for_binding(&self, e: ElementId) -> Option<Scope> {
        let mut made = None;
        self.in_scope_of(e, || made = Some(create_scope(None)));
        made
    }

    /// Puts a binding's scope in `slot` and disposes the one it replaces. Not generic, so it is
    /// compiled once.
    #[inline(never)]
    fn keep_binding(
        &self,
        e: ElementId,
        slot: fn(&mut Element) -> &mut Option<Scope>,
        scope: Scope,
    ) {
        let old = match self.tree.borrow_mut().elements.get_mut(e) {
            Some(element) => slot(element).replace(scope),
            // Removed by its own binding's first run, so the new scope goes too.
            None => Some(scope),
        };
        if let Some(old) = old {
            old.dispose();
        }
    }

    /// Sets what an accessibility click on `e` does, instead of calling its tap handlers.
    ///
    /// A later call replaces the handler.
    pub fn on_activate(&mut self, e: ElementId, mut f: impl FnMut() + 'static) {
        let mut f = owned(move |()| f());
        let handler: ActivateHandler = Box::new(move || f(()));
        self.set_a11y_handler(e, handler, |el| &mut el.rare.on_activate);
    }

    /// Makes the elements inside `e` one Tab stop, or one stop each again with `false`.
    ///
    /// - Tab passes the group in one step. It enters at the member whose [`Semantics::selected`] is
    ///   true, or the [`Role::Radio`](crate::Role::Radio) whose [`Semantics::toggled`] is true,
    ///   also when that one is scrolled out of view. Without one it enters at the first member, or
    ///   the last going backwards.
    /// - Arrows move inside the group and stop at its ends.
    /// - Enter, Space, clicks and the accessibility tree do not change.
    ///
    /// Groups do not nest: the outer one decides.
    pub fn set_focus_group(&mut self, e: ElementId, on: bool) {
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            element.focus_group = on;
        }
    }

    /// Calls `f` for `key` with exactly `mods` as an app-level shortcut, while `e` is shown and not
    /// behind a modal element.
    ///
    /// A shortcut gets only a key that nothing else took. A focused field that uses Ctrl+A keeps
    /// it, for example. [`App::key_event`](crate::App::key_event) lists the order. A held key runs
    /// `f` once. Shortcuts do not show the focus ring.
    ///
    /// With several shown bindings of one key, the one made last runs. A later call with the same
    /// element, key and modifiers replaces the handler.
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
                    .rare
                    .shortcuts
                    .iter_mut()
                    .find(|s| s.key == key && s.mods == mods)
                {
                    Some(slot) => std::mem::swap(&mut slot.handler, &mut handler),
                    None => element.rare.shortcuts.push(ShortcutSlot {
                        key,
                        mods,
                        handler: handler.take(),
                    }),
                }
                tree.register_shortcut_target(e);
            }
        }
        // The replaced or refused handler drops with no borrow held.
        drop(handler);
    }

    /// Calls `f` for the context-menu key ([`Key::ContextMenu`](crate::Key::ContextMenu)) while `e`
    /// or an element inside it has the focus. The nearest such handler from the focus up takes the
    /// key, unless its element is disabled. It gives the keyboard what a long press or a swipe
    /// offers.
    ///
    /// A later call replaces the handler.
    pub fn on_context_key(&mut self, e: ElementId, mut f: impl FnMut() + 'static) {
        let mut f = owned(move |()| f());
        let handler: ActivateHandler = Box::new(move || f(()));
        self.set_handler(e, handler, |el| &mut el.rare.on_context_key);
    }

    /// Scrolls `e` by a page, for an accessibility service and the keyboard. `f` gets the
    /// [`ScrollStep`] and returns true when the view moved, false at its end.
    ///
    /// A later call replaces the handler.
    pub fn on_scroll_page(&mut self, e: ElementId, f: impl FnMut(ScrollStep) -> bool + 'static) {
        let handler: ScrollPageHandler = Box::new(owned(f));
        self.set_a11y_handler(e, handler, |el| &mut el.rare.on_scroll_page);
    }

    /// Calls `f` with the wheel and trackpad scrolling that reaches `e` along `axis`, in dp and
    /// dp/s. `f` returns true when the view moved. On false, at its edge, the scroll goes to the
    /// element around `e`. [`App::scroll_input`](crate::App::scroll_input) describes the routing.
    ///
    /// For [`AxisScroll::Begin`], true takes the whole trackpad scroll, and the results for its
    /// `Update` and `End` are ignored. Its `delta_dp` only shows the direction. With [`Axis::Both`]
    /// the delta is along whichever axis is larger.
    ///
    /// A later call replaces the handler and the axis.
    pub fn on_scroll_input(
        &mut self,
        e: ElementId,
        axis: Axis,
        f: impl FnMut(AxisScroll) -> bool + 'static,
    ) {
        let mut handler: Option<ScrollInputHandler> = Some(Box::new(owned(f)));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.rare.on_scroll_input, &mut handler);
            element.rare.scroll_input_axis = axis;
        }
        drop(handler);
    }

    /// Tells accessibility services where the scroller `e` is
    /// ([`on_scroll_page`](Self::on_scroll_page)). `f` gives `(offset, max)` in dp along its axis.
    /// The tree then offers only the directions that can still move. Without a binding it offers
    /// both.
    ///
    /// The offset is clamped to `0..=max`. A value that is not finite counts as no position. A
    /// later call replaces the binding.
    pub fn bind_scroll_position(&mut self, e: ElementId, f: impl Fn() -> (f32, f32) + 'static) {
        let tree = self.weak();
        self.rebind(
            e,
            |element| &mut element.rare.scroll_position_binding,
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

    /// Returns a test of whether an element lies in `root`'s subtree, `root` included, at the time
    /// the test runs. For bindings and handlers. It gives false when the tree cannot be read then,
    /// so treat false as "not known to be inside".
    pub fn within(&self, root: ElementId) -> impl Fn(ElementId) -> bool + 'static {
        let tree = self.weak();
        move |e| {
            let Some(tree) = tree.upgrade() else {
                return false;
            };
            tree.try_borrow().is_ok_and(|tree| tree.within(e, root))
        }
    }

    /// Returns a test of whether a shown [modal](crate::Semantics::modal) element covers `e`: true
    /// while the one drawn last does not hold `e`.
    ///
    /// The keyboard and accessibility services stay inside a modal element without this. A touch
    /// reaches what the modal element does not cover, so a control beside it asks here. The test
    /// walks the tree, so call it in a handler and not in a binding. It gives false when the tree
    /// cannot be read.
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
    /// [`Role::Button`](crate::Role::Button) child with the text of `label`. For what only a
    /// gesture, such as a swipe, can reach. The keyboard focus does not stop on it, so keyboard
    /// users need another way.
    ///
    /// `label` is a binding. While it gives an empty text, the action is not in the tree.
    ///
    /// Each call adds one action that stays as long as `e`, so call it in the scope that built `e`.
    /// Debug builds check this.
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
                element.rare.a11y_actions.push(A11yAction {
                    label: String::new(),
                    run: run.take(),
                });
                tree.a11y_dirty = true;
                element.rare.a11y_actions.len() - 1
            })
        };
        // A refused handler drops with no borrow held.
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

    /// Marks `e` as a scroll container, or clears the mark. Presses below it show only after 100 ms
    /// or at the `Up` of a quick tap, so that scrolling never flashes highlights.
    pub fn set_scrollable(&mut self, e: ElementId, on: bool) {
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            element.scrollable = on;
        }
    }

    /// Marks `e`, in the content of a scroller, as pinned over its siblings, such as a section
    /// header that stays at the top. Clears the mark with `false`. The accessibility tree and the
    /// focus order have it before its siblings. The paint order does not change.
    ///
    /// Going back with the keyboard, the rows above the view come before it. The focus in it
    /// scrolls nothing.
    pub fn set_pinned(&mut self, e: ElementId, on: bool) {
        self.tree.borrow_mut().set_pinned(e, on);
    }

    /// Tells the keyboard focus that bars float over the scroller `e`. `f` gives the dp they cover
    /// at the start and the end of its viewport, along its scroll axis.
    ///
    /// With nothing focused, Tab then starts at the first stop that no bar covers, so that nothing
    /// scrolls. Other moves do not change. The scroller must report its position with
    /// [`bind_scroll_position`](Self::bind_scroll_position), or the insets have no effect. A value
    /// that is negative or not finite becomes 0, and insets that leave no room count as none.
    pub fn bind_content_inset(&mut self, e: ElementId, f: impl Fn() -> (f32, f32) + 'static) {
        let tree = self.weak();
        effect(move || {
            let inset = f();
            if let Some(tree) = tree.upgrade() {
                tree.borrow_mut().set_content_inset(e, inset);
            }
        });
    }

    /// Makes `e` scroll to show a rect of a focused descendant. `f(top, bottom)` gets the rect in
    /// `e`'s local dp along its scroll axis, where the next paint puts it, so `0..e's length` is
    /// what shows. The axis is x if `e` has a horizontal [`on_pan`](BuildCx::on_pan), and y
    /// otherwise.
    ///
    /// After a painted frame the app asks the nearest `on_reveal` ancestor of the focused element
    /// ([`Env::focus`]):
    ///
    /// - when the focus moves,
    /// - when the text or the selection of a focused field changes,
    /// - when that ancestor gets shorter, for example because the keyboard came up.
    ///
    /// The rect is the field's caret, or the whole box of another element, with 16 dp on both
    /// sides. The user's own scrolling never asks. A culled field is shown by its whole box first
    /// and by its caret after the next paint.
    ///
    /// A later call replaces the handler.
    pub fn on_reveal(&mut self, e: ElementId, mut f: impl FnMut(f32, f32) + 'static) {
        let mut f = owned(move |(top, bottom)| f(top, bottom));
        let handler: RevealHandler = Box::new(move |t, b| f((t, b)));
        self.set_handler(e, handler, |el| &mut el.rare.on_reveal);
    }

    /// Makes a reveal of the text input `e`'s caret reach `below()` dp further down, for what the
    /// widget shows under the field, such as an error line (see [`BuildCx::on_reveal`]). Read
    /// untracked at each reveal. A value that is negative or not finite becomes 0. A horizontal
    /// reveal ignores it. A later call replaces it.
    pub fn bind_reveal_below(&mut self, e: ElementId, below: impl Fn() -> f32 + 'static) {
        let below: RevealBelow = Rc::new(below);
        self.set_handler(e, below, |el| &mut el.rare.reveal_below);
    }

    /// Rebuilds the children of `parent` whenever a signal that `build` reads changes. The elements
    /// of the previous run are disposed first, with everything else that run created.
    ///
    /// Every signal `build` reads directly rebuilds the whole list. Read what a single child needs
    /// inside that child's bindings, or use [`BuildCx::bind_keyed_children`] to keep children
    /// across changes.
    ///
    /// The children live as long as `parent`, whichever scope calls this. A later `bind_children`
    /// or `bind_keyed_children` replaces the binding and its children.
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
                    // Ids are generational, so a removed parent never comes back.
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

    /// Children of `parent` by key, in the order of `keys`. A child whose key stays is kept, a new
    /// key is built, and a child whose key is gone is disposed.
    ///
    /// `keys` runs again when what it reads changes. `build` runs untracked in the key's own scope.
    /// A repeated key counts once. The binding owns `parent`'s children, so do not set them
    /// elsewhere.
    ///
    /// If `build` panics, what it built is disposed, the panic goes on to the flush, and the key is
    /// built again on the next run.
    ///
    /// The children live as long as `parent`, whichever scope calls this. A later `bind_children`
    /// or `bind_keyed_children` replaces the binding and its children.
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
                // The binding's own scope, inside `parent`'s. It owns the rows' scopes.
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

    /// `e`'s layout frame in dp, relative to its parent's border box, as a signal. It is written
    /// after each layout that moves `e`, before the paint. All zeros before the first layout.
    ///
    /// The effects it drives may change the layout, which then runs again, at most 3 times per
    /// frame. What still moves goes on in the next frames, for at most 8 in a row (see
    /// [`FrameOutput::effects_capped`](crate::FrameOutput::effects_capped)). A size bound to itself
    /// therefore never settles.
    ///
    /// The signal is disposed with `e`, so read it only from `e`'s scope or below. For a removed
    /// `e` it never changes.
    pub fn frame_signal(&mut self, e: ElementId) -> Signal<LayoutFrame> {
        let found = {
            let tree = self.tree.borrow();
            tree.elements
                .get(e)
                .map(|el| (el.rare.frame_signal, tree.layout.frame(el.node)))
        };
        let frame = match found {
            Some((Some(existing), _)) => return existing,
            Some((None, frame)) => frame,
            None => return signal(LayoutFrame::default()),
        };
        let scope = self.tree.borrow().elements.get(e).and_then(|el| el.scope);
        let Some(scope) = scope.filter(|s| s.is_alive()) else {
            // No live scope to own it. Kept off `e`, so that no signal outliving `e` is ever
            // written.
            return signal(frame);
        };
        let s = scope.run(|| signal(frame));
        let mut tree = self.tree.borrow_mut();
        if let Some(el) = tree.elements.get_mut(e) {
            el.rare.frame_signal = Some(s);
            tree.framed.push(e);
        }
        s
    }

    /// The values the platform sets.
    pub fn env(&self) -> Env {
        self.env
    }
}
