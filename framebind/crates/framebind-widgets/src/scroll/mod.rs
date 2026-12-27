//! The scroll view: a clipping viewport over one content box that drags, flings and bounces
//! at its edges, with the platform's fling and overscroll.
//!
//! The offset is a paint translation of the content ([`BuildCx::bind_transform`]), so
//! scrolling repaints but never lays out again. Time comes only from the pointer events, the
//! scroll input and the frames: a fling runs in a [`ticker`](framebind_core::ticker) that the
//! release starts at the `Up`'s time, or at the time of a trackpad scroll's end. The exception
//! is a fling the host runs
//! ([`FlingCurve::Host`](framebind_core::FlingCurve::Host)), which follows the platform's clock
//! through the host's reports.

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
// The physics tests in `tests/mod.rs` reach these through `super`.
#[cfg(test)]
use physics::{Motion, Scroll};
#[cfg(test)]
use spline::{fling_extent, spline};

/// Builds the content's children; it gets the viewport, whose frame signal it may read (from
/// the scope it builds in), and the offset shown (a signal of the view's own, alive as long as
/// it is, unlike the one bound with [`ScrollView::offset`]).
type BuildChildren = Box<dyn FnOnce(&mut BuildCx, ElementId, Signal<f32>) -> Vec<ElementId>>;

/// What the viewport tells accessibility services.
type BuildSemantics = Box<dyn Fn() -> Semantics>;

/// What a handle's row call ([`ScrollHandle::jump_to_row`], [`ScrollHandle::animate_to_row`])
/// asks the list: the top, in dp, of the row with an index (clamped into the rows), or `None`
/// when there is no row. The scroll view goes there next, so a measured list notes the row and
/// keeps the view on it.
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

/// A vertical scroll view over `content`, stacked top to bottom ([`ScrollView::horizontal`]
/// for side by side). The viewport clips the content, which is laid out at its full length
/// along the scroll axis (it never shrinks) and stretched across it.
///
/// Along its parent's main axis the viewport fills what the parent gives it, and asks for
/// nothing itself (CSS `flex: 1 1 0`): however long the content, its siblings keep their
/// size. In a parent without a definite size (another scroll's content) that is 0, so there
/// use [`ScrollView::fit`] (as long as its content) or [`ScrollView::extent`] (a fixed
/// length).
///
/// - A drag moves the content with the finger; past an edge it follows with rubber-band
///   resistance, at most 25% of the viewport. Content caught past an edge (in a bounce)
///   follows the finger 1:1 back towards the edge.
/// - A release flings with the finger's velocity, within the host's limits
///   ([`Env::fling`](framebind_core::Env::fling); by default a release under 20 dp/s does not
///   fling and one over 8,000 dp/s flings at 8,000). Where the host runs flings
///   ([`FlingCurve::Host`](framebind_core::FlingCurve::Host): Android), the fling is the
///   platform's own scroller's; under [`FlingCurve::Decay`](framebind_core::FlingCurve::Decay)
///   (the Apple host's), UIKit's deceleration, the speed times 0.998 every millisecond, which
///   goes about 0.4995 times the release speed and ends under half a dp per second; elsewhere,
///   Android's `OverScroller` spline. Either way it goes as far and lasts as long as a
///   platform list. A fling that reaches an edge hands its
///   velocity at that moment to a [`SpringConfig::SNAPPY`](framebind_core::SpringConfig::SNAPPY)
///   spring that overshoots the edge (by at most 25% of the viewport) and brings it back; a
///   release past an edge springs back too.
/// - A touch during a fling stops it at once, holds the content where it stopped, and does
///   not tap the row under it (pans still claim it, so the touch can drag on from the hold).
///   Lifted without a drag, or taken by another view's pan, it lets go of the content there. A
///   touch during a bounce holds the content past the edge the same way, and lets go into the
///   bounce again; a touch during an animated scroll ([`ScrollHandle::animate_to`]) stops it
///   as it stops a fling.
/// - **Wheel and trackpad** ([`BuildCx::on_scroll_input`]): a wheel step moves the content by
///   its delta at once, within the range, with no rubber band and no fling, and stops the motion
///   it moves the content out of. A trackpad scroll is a drag with no finger down: its begin
///   stops a fling or grabs a bounce, each update moves the content with the drag's rubber band
///   past an edge, and its end flings with the release velocity or springs back. A view at the
///   edge a step or a begin's first move points at, and a view with nothing to scroll, do not
///   take it: the view around gets it (a begin no view took that way is offered once more, with
///   no direction, to the views along the axis, outermost first and moving inwards, so a list
///   with nothing around it that can scroll stretches at its edge). The deltas are not divided by
///   a zoom the view is drawn at, as a pan's are.
/// - Rows below it show their press highlight late ([`BuildCx::set_scrollable`]), so scrolling
///   never flashes them.
/// - When the content or the viewport changes size, the offset is clamped to the new range.
///   Under a dragging finger the content stays in view instead: past the new end it shows no
///   further out than it did past the old one, and it follows the finger on from there.
/// - It keeps a focused field's caret in view ([`BuildCx::on_reveal`]): when the field asks,
///   and the caret (plus 16 dp) does not show, it stops any fling and jumps just far enough,
///   clamped to the range. An ask while the user drags it waits for the finger to lift (the
///   user's scroll wins until then): if the same element still has the focus then, its caret
///   is revealed where it is by then (it may have moved during the drag).
/// - **Keys** ([`App::key_event`](framebind_core::App::key_event)): Tab, and the arrows along its
///   axis, page it when the focus would leave it while it has more that way, then focus what
///   came into view. With no control showing inside, it takes the focus itself (a `Primary`
///   ring), so text alone still scrolls by keys.
/// - **Scroll bar** ([`ScrollView::scroll_bar`]): a bar along its end edge (its bottom edge when it
///   scrolls sideways) shows where it is scrolled, as the look draws it
///   ([`Controls::scroll_bar`](crate::Controls::scroll_bar)): a thin bar that fades after
///   scrolling and lies over the content's edge, or one that stays and takes room beside the
///   content. A drag of the thumb scrolls the view, and a click on the track beside the thumb
///   pages it as an accessibility page does. It shows only while there is something to scroll,
///   and lets input through while it does not show. With [`ScrollBar::Look`], the default, the
///   view has a bar at `Density::Compact` and none at `Density::Touch`, where it builds none;
///   [`ScrollBar::Always`] has one at every density and [`ScrollBar::Never`] none.
/// - To accessibility services it is a scroll view that tells them where it is scrolled
///   ([`BuildCx::bind_scroll_position`]) and pages ([`BuildCx::on_scroll_page`]): a page jumps one
///   viewport less 48 dp (at most half a viewport is kept, in a short one), clamped to the
///   range, and stops any motion. A page towards an end it is at does nothing.
///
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
    ScrollView {
        horizontal: false,
        size: Size::Fill,
        offset: None,
        content: Box::new(move |cx, _viewport, _shown| content.build_all(cx)),
        semantics: None,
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

/// A vertical scroll view whose content is built knowing the viewport and the offset shown (a
/// virtual list reads them to know which rows show), telling accessibility services
/// `semantics` instead of a plain scroll view's.
pub(crate) fn scroll_view_over(
    content: impl FnOnce(&mut BuildCx, ElementId, Signal<f32>) -> Vec<ElementId> + 'static,
    semantics: impl Fn() -> Semantics + 'static,
) -> ScrollView {
    ScrollView {
        horizontal: false,
        size: Size::Fill,
        offset: None,
        content: Box::new(content),
        semantics: Some(Box::new(semantics)),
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

impl ScrollView {
    /// Scrolls left to right, with the content side by side.
    pub fn horizontal(mut self) -> Self {
        self.horizontal = true;
        self
    }

    /// Binds the offset (dp from the start; negative or past the end while overscrolled) to
    /// `s`, both ways: the scroll view writes it every frame it moves, and `s.set(x)` from
    /// outside jumps there, clamped to the scroll range, stopping any motion, even when `x` is
    /// the current offset (a value that is not finite is refused, and the current offset
    /// written back). A value set before the first layout is clamped once the sizes are known.
    ///
    /// An outside write of the very value the view wrote since the last flush cannot be told
    /// from the view's own write, and is not a jump.
    ///
    /// If `s` is disposed before the view, the view scrolls on as if it had none.
    pub fn offset(mut self, s: Signal<f32>) -> Self {
        self.offset = Some(s);
        self
    }

    /// Sizes the viewport by its content along its parent's main axis (CSS `flex: 0 1 auto`),
    /// for a strip inside a parent without a definite size: a horizontal strip in a vertical
    /// scroll's content, say, is as tall as its content and as wide as the page.
    ///
    /// In a parent with a definite size, a fit viewport starts from its content's full length
    /// and shrinks with its siblings, which then shrink too (a list's content is huge).
    pub fn fit(mut self) -> Self {
        self.size = Size::Fit;
        self
    }

    /// Makes the viewport `dp` long along its parent's main axis (`flex: 0 0 dp`): its height
    /// in a column, its width in a row. Not finite or negative: 0.
    pub fn extent(mut self, dp: f32) -> Self {
        self.size = Size::Extent(finite(dp).max(0.0));
        self
    }

    /// Calls `f` with the new [`ScrollPhase`] each time it changes: once per change, after the
    /// event or the frame that made it, never once per frame. It starts at
    /// [`ScrollPhase::Idle`], which is not told.
    ///
    /// - A pan's claim, or a trackpad scroll's begin, is `Dragging`; its release is `Flinging`,
    ///   `Bouncing` (released past an edge) or `Idle` (no fling). A fling that reaches an edge
    ///   is `Bouncing`, and the end of the motion `Idle`.
    /// - A touch that stops a fling, a bounce or an animated scroll is `Dragging` when it goes
    ///   down (the finger holds the content, as on a Compose list) and stays `Dragging` through
    ///   its pan's claim; lifted without a drag it is `Idle` (`Bouncing`, then `Idle`, when it
    ///   held the content past an edge), and another view's pan that takes the touch ends the
    ///   hold the same way. A touch at rest tells nothing until its pan claims.
    /// - An animated scroll ([`ScrollHandle::animate_to`]) is `Animating`, then `Idle` when it
    ///   lands; a jump at rest tells nothing.
    /// - A wheel step moves the content at once: it tells nothing at rest, and `Idle` when it
    ///   stops a motion. A jump, a page or a reveal that stops a motion tells `Idle` too.
    /// - Overscroll is not a phase: the offset ([`ScrollView::offset`]) is negative or past the
    ///   end while it lasts.
    ///
    /// `f` runs with no borrow of the view held and untracked, so it may read signals and
    /// change the scroll (a jump); a change it makes is told after it returns. At most 8
    /// phases are told per event or frame: an `f` that changes the phase each time it is
    /// called hears the rest at the next event or frame, and the app gets one
    /// `ScrollPhaseLoop` warning ([`App::take_warnings`](framebind_core::App::take_warnings)).
    pub fn on_phase(mut self, f: impl FnMut(ScrollPhase) + 'static) -> Self {
        self.on_phase = Some(Box::new(f));
        self
    }

    /// Binds `handle` to the view: its [`ScrollHandle::jump_to`] and
    /// [`ScrollHandle::animate_to`] then move this view's content, until the view goes or
    /// another view binds the handle (the last binding wins). The row calls
    /// ([`ScrollHandle::jump_to_row`], [`ScrollHandle::animate_to_row`]) do nothing on a scroll
    /// view, which has no rows: bind the handle to a [`VirtualList`](crate::VirtualList) for
    /// them.
    pub fn handle(mut self, handle: ScrollHandle) -> Self {
        self.handle = Some(handle);
        self
    }

    /// Whether the view draws a scroll bar: [`ScrollBar::Look`] (the default) as the look and the
    /// density say, [`ScrollBar::Always`] a bar that stays at any density, [`ScrollBar::Never`]
    /// none. A bar that stays takes room beside the content; one that fades lies over it. The bar
    /// is hidden from accessibility services, which scroll the view through its own pages.
    pub fn scroll_bar(mut self, bar: ScrollBar) -> Self {
        self.scroll_bar = bar;
        self
    }

    /// Keeps `inset`'s room at each end of the content for bars that float over it: the content
    /// is laid out that much further in (its first row rests `start` dp from the viewport's
    /// start and its last `end` dp from its end), and scrolls under the bars to the viewport's
    /// edges. The scroll bar runs between the insets, a focused field's caret and an
    /// accessibility page keep to the box between them, and a list builds the rows under the
    /// bars too. It follows `inset`: a write lays the content out again (the keyboard came up and
    /// the bar went). A later call, or [`ScrollView::under_bars`], replaces it.
    pub fn content_inset(mut self, inset: Signal<ContentInset>) -> Self {
        self.inset = InsetSource::Own(inset);
        self
    }

    /// Takes the content inset of the nearest [`bars_inset`] around the view, as
    /// [`ScrollView::content_inset`] does with its own; outside one it keeps no room. A page
    /// sets it once, and the place that lays the bars over its pages says how much room they
    /// take. A later call, or [`ScrollView::content_inset`], replaces it.
    pub fn under_bars(mut self) -> Self {
        self.inset = InsetSource::Bars;
        self
    }

    /// Lets a pull down at the top refresh the content: see [`refresh`](crate::refresh). A view
    /// that scrolls [sideways](ScrollView::horizontal) has no top to pull at and ignores it.
    pub fn refresh(mut self, refresh: Refresh) -> Self {
        self.refresh = Some(refresh);
        self
    }

    /// The inset of a view built for a list, which resolved it already.
    pub(crate) fn inset_source(mut self, inset: InsetSource) -> Self {
        self.inset = inset;
        self
    }

    /// Keeps a focused element and a page clear of `cover` dp more at the start than the inset
    /// does: what a list's sticky row hides. The content is not laid out for it.
    pub(crate) fn cover(mut self, cover: Signal<f32>) -> Self {
        self.cover = Some(cover);
        self
    }

    /// Gives the view what a handle's row calls ask (a list's).
    pub(crate) fn row_call(mut self, row_call: RowCall) -> Self {
        self.row_call = Some(row_call);
        self
    }

    /// Binds `hook` to the view: its [`ScrollHook::correct`] then moves this view's position and
    /// keeps its motion (a measured list's, when rows above the ones in view change height).
    pub(crate) fn scroll_hook(mut self, hook: ScrollHook) -> Self {
        self.scroll_hook = Some(hook);
        self
    }
}

/// How the viewport is sized along its parent's main axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Size {
    /// `flex: 1 1 0`: what the parent gives it, never what the content asks for.
    Fill,
    /// `flex: 0 1 auto`: its content's length.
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

/// A finite number, or 0.
pub(crate) fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[cfg(test)]
pub(crate) mod tests;
