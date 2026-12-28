//! The scroll view: a clipping viewport over a content box, with the platform's fling and
//! overscroll.
//!
//! The offset is a paint transform, so scrolling needs no layout. Time comes from the events and
//! the frames. Only a fling that the host runs
//! ([`FlingCurve::Host`](framebind_core::FlingCurve::Host)) follows the platform's clock.

mod bar;
mod decay;
mod glide;
mod handle;
mod inset;
mod phase;
mod physics;
mod spline;
mod view;

use framebind_core::{BuildCx, Dimension, Direction, ElementId, LayoutStyle, Semantics, Signal};

use crate::containers::Children;
use crate::refresh::Refresh;

pub use bar::ScrollBar;
pub use handle::ScrollHandle;
pub use inset::{ContentInset, bars_inset};
pub(crate) use inset::{Inset, InsetSource};
use phase::PhaseListener;
pub use phase::ScrollPhase;
pub(crate) use physics::LastMove;
pub(crate) use view::ScrollHook;

pub(crate) use physics::{rubber, unrubber};
// The physics tests reach these through `super`.
#[cfg(test)]
use physics::{Motion, Scroll};
#[cfg(test)]
use spline::{fling_extent, spline};

/// Builds the content's children from the viewport and the offset shown, which is a signal of the
/// view's own.
type BuildChildren = Box<dyn FnOnce(&mut BuildCx, ElementId, Signal<f32>) -> Vec<ElementId>>;

type BuildSemantics = Box<dyn Fn() -> Semantics>;

/// Gives the list's offset for a row call of a handle, or `None` without rows. The scroll view goes
/// there next, so a measured list takes the call as a request to keep that row.
pub(crate) type RowCall = Box<dyn Fn(usize) -> Option<f32>>;

/// A scroll view: see [`scroll_view`].
#[must_use]
pub struct ScrollView {
    horizontal: bool,
    size: Size,
    offset: Option<Signal<f32>>,
    content: BuildChildren,
    semantics: Option<BuildSemantics>,
    on_phase: Option<PhaseListener>,
    handle: Option<ScrollHandle>,
    row_call: Option<RowCall>,
    scroll_hook: Option<ScrollHook>,
    scroll_bar: ScrollBar,
    inset: InsetSource,
    refresh: Option<Refresh>,
    cover: Option<Signal<f32>>,
}

/// A vertical scroll view over `content`, stacked from top to bottom. [`ScrollView::horizontal`]
/// turns it sideways.
///
/// It fills the room its parent gives it along the main axis and asks for none. In a parent without
/// a definite size, such as another scroll's content, use [`ScrollView::fit`] or
/// [`ScrollView::extent`].
///
/// - Drags, flings and overscroll work as on the platform
///   ([`Env::fling`](framebind_core::Env::fling)). A touch stops a moving view and does not tap
///   what is under it.
/// - A mouse wheel moves the content at once, and a trackpad scrolls it as a finger does. At its
///   edge the view leaves the scroll to the view around it.
/// - The caret of a focused field is kept in view.
/// - Tab and the arrow keys scroll when the focus reaches the end of what is visible. A view with
///   nothing to focus takes the focus itself.
/// - Screen readers get a scroll view with its position that they can page.
/// ```
/// use framebind_core::View;
/// use framebind_widgets::{scroll_view, text};
///
/// fn app() -> impl View {
///     let lines: Vec<_> = (1..=40).map(|n| text(format!("Line {n}"))).collect();
///     scroll_view(lines)
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn scroll_view<C: Children + 'static>(content: C) -> ScrollView {
    vertical(
        Box::new(move |cx, _viewport, _shown| content.build_all(cx)),
        None,
    )
}

fn vertical(content: BuildChildren, semantics: Option<BuildSemantics>) -> ScrollView {
    ScrollView {
        horizontal: false,
        size: Size::Fill,
        offset: None,
        content,
        semantics,
        on_phase: None,
        handle: None,
        row_call: None,
        scroll_hook: None,
        scroll_bar: ScrollBar::Look,
        inset: InsetSource::None,
        refresh: None,
        cover: None,
    }
}

/// A vertical scroll view whose content is built from the viewport and the offset shown, as a
/// virtual list needs. `semantics` replaces the scroll view's own.
pub(crate) fn scroll_view_over(
    content: impl FnOnce(&mut BuildCx, ElementId, Signal<f32>) -> Vec<ElementId> + 'static,
    semantics: impl Fn() -> Semantics + 'static,
) -> ScrollView {
    vertical(Box::new(content), Some(Box::new(semantics)))
}

impl ScrollView {
    /// Scrolls sideways, with the content side by side.
    pub fn horizontal(mut self) -> Self {
        self.horizontal = true;
        self
    }

    /// Binds the offset to `s`, both ways, in dp from the start. The view writes it on every frame
    /// that it moves. Setting it jumps there, clamped to the range, and stops any motion.
    ///
    /// While overscrolled the offset is negative or past the end. A value that is not finite is
    /// refused and replaced by the current offset. Setting the value that the view itself has just
    /// written is not a jump.
    pub fn offset(mut self, s: Signal<f32>) -> Self {
        self.offset = Some(s);
        self
    }

    /// Makes the viewport as long as its content along the parent's main axis, such as for a
    /// horizontal strip in a page that scrolls. In a parent with a definite size its siblings may
    /// then shrink.
    pub fn fit(mut self) -> Self {
        self.size = Size::Fit;
        self
    }

    /// The viewport's length along its parent's main axis, in dp. Values that are not finite or
    /// negative count as 0.
    pub fn extent(mut self, dp: f32) -> Self {
        self.size = Size::Extent(finite(dp).max(0.0));
        self
    }

    /// Calls `f` with the new [`ScrollPhase`] each time it changes, and not on every frame. The
    /// first phase is [`ScrollPhase::Idle`], which is not reported.
    ///
    /// A touch that stops a moving view is `Dragging` as soon as it goes down. Jumps and wheel
    /// steps report nothing at rest, and `Idle` when they stop a motion.
    ///
    /// `f` may scroll the view. At most 8 phases are reported per event or frame. A listener that
    /// causes more hears the rest later, and the app gets a `ScrollPhaseLoop` warning
    /// ([`App::take_warnings`](framebind_core::App::take_warnings)).
    pub fn on_phase(mut self, f: impl FnMut(ScrollPhase) + 'static) -> Self {
        self.on_phase = Some(Box::new(f));
        self
    }

    /// Binds `handle` to the view, which it then scrolls. A handle that is bound twice moves the
    /// view bound last. Its row calls need a [`VirtualList`](crate::VirtualList) or a grid.
    pub fn handle(mut self, handle: ScrollHandle) -> Self {
        self.handle = Some(handle);
        self
    }

    /// Whether the view draws a scroll bar. By default ([`ScrollBar::Look`]) the look and the
    /// density decide.
    pub fn scroll_bar(mut self, bar: ScrollBar) -> Self {
        self.scroll_bar = bar;
        self
    }

    /// Keeps room at both ends of the content for bars that float over it. The content scrolls
    /// under the bars to the viewport's edges, and its first and last rows come to rest clear of
    /// them. The scroll bar, the caret and pages of a screen reader keep to the part between the
    /// bars.
    pub fn content_inset(mut self, inset: Signal<ContentInset>) -> Self {
        self.inset = InsetSource::Own(inset);
        self
    }

    /// Takes the inset of the nearest [`bars_inset`] around the view, or none without one.
    pub fn under_bars(mut self) -> Self {
        self.inset = InsetSource::Bars;
        self
    }

    /// Lets a pull down at the top refresh the content. See [`refresh`](crate::refresh). A
    /// [horizontal](ScrollView::horizontal) view ignores it.
    pub fn refresh(mut self, refresh: Refresh) -> Self {
        self.refresh = Some(refresh);
        self
    }

    /// For a view built by a list, which has resolved the inset already.
    pub(crate) fn inset_source(mut self, inset: InsetSource) -> Self {
        self.inset = inset;
        self
    }

    /// What a list's sticky row hides at the start, in dp, on top of the inset. Focused elements
    /// and pages stay clear of it. The layout does not change.
    pub(crate) fn cover(mut self, cover: Signal<f32>) -> Self {
        self.cover = Some(cover);
        self
    }

    /// Set by a list.
    pub(crate) fn row_call(mut self, row_call: RowCall) -> Self {
        self.row_call = Some(row_call);
        self
    }

    /// Lets a measured list correct the view's position through `hook`.
    pub(crate) fn scroll_hook(mut self, hook: ScrollHook) -> Self {
        self.scroll_hook = Some(hook);
        self
    }
}

/// The viewport's size along its parent's main axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Size {
    /// `flex: 1 1 0`.
    Fill,
    /// `flex: 0 1 auto`.
    Fit,
    /// `flex: 0 0 dp`.
    Extent(f32),
}

impl Size {
    fn layout(self, direction: Direction) -> LayoutStyle {
        let (grow, shrink, basis) = match self {
            Size::Fill => (1.0, 1.0, Dimension::Dp(0.0)),
            Size::Fit => (0.0, 1.0, Dimension::Auto),
            Size::Extent(dp) => (0.0, 0.0, Dimension::Dp(dp)),
        };
        LayoutStyle {
            direction,
            grow,
            shrink,
            basis,
            ..LayoutStyle::default()
        }
    }
}

/// `v`, or 0 if it is not finite.
pub(crate) fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[cfg(test)]
pub(crate) mod tests;
