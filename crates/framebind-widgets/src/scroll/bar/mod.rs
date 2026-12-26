//! A scroll view's bar: a thumb along the viewport's end edge that shows where the content is
//! scrolled and how much of it shows. A drag of the thumb scrolls the view, and a click on the
//! track beside the thumb pages it ([`ScrollBar`]).
//!
//! The bar is a strip, the last child of the scrolled content, placed at its end edge along its
//! whole length, with a track and a thumb inside it. The viewport paints the content moved back
//! by the offset, so the strip moves the track forward by as much to keep it in the viewport, and
//! the track moves the thumb to its place. Scrolling therefore changes two transforms and never
//! lays the bar out. The bar draws with element visuals, not a canvas: a canvas's first repaint
//! leaves one more reactive node behind, which would count as a rebuild under rule 5 of the
//! component contract.
//!
//! The view builds the bar only where it can show ([`can_show`]): with [`ScrollBar::Look`] it
//! builds it when the density turns `Compact` and drops it when it turns `Touch`. A bar that
//! stays takes room beside the content ([`lasting_width`]); one that fades lies over it.

mod fade;

use std::rc::Rc;

use framebind_core::{
    Axis, BuildCx, Cursor, Density, Dimension, Edges, ElementId, LayoutFrame, LayoutStyle, Offsets,
    PanEvent, PanPhase, Position, Rgba, Role, ScrollStep, Semantics, Signal, Transform, Visual,
    effect, signal, untrack,
};

use self::fade::Fade;
use super::Inset;
use super::view::Control;
use crate::control_styles::ScrollBarStyle;
use crate::look::{ThemeSource, theme_source};
use crate::theme::faded;

#[cfg(test)]
pub(crate) use fade::{FADE_HOLD_MS, FADE_STEP_MS, FADE_STEPS};

/// Whether a scroll view draws a bar ([`ScrollView::scroll_bar`](crate::ScrollView::scroll_bar)).
/// More choices may come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ScrollBar {
    /// As the look and the density say: at `Density::Compact` the look's
    /// [`ScrollBarStyle`], which fades after scrolling or stays; at `Density::Touch` none.
    #[default]
    Look,
    /// A bar that stays, at any density, with the look's sizes and colours.
    Always,
    /// No bar, and no element for one.
    Never,
}

/// How a bar that shows behaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// It shows while the view scrolls and then fades, over the content.
    Fades,
    /// It shows while there is something to scroll, beside the content.
    Stays,
}

impl ScrollBar {
    /// How a bar of this choice behaves with `style`: [`ScrollBar::Always`] stays, and
    /// [`ScrollBar::Look`] does as the look says.
    fn mode(self, style: &ScrollBarStyle) -> Mode {
        match self {
            ScrollBar::Look if style.fades => Mode::Fades,
            _ => Mode::Stays,
        }
    }
}

/// Whether a bar of `choice` can show at `density`: [`ScrollBar::Look`] at `Compact` only,
/// [`ScrollBar::Always`] at every density, [`ScrollBar::Never`] nowhere. The view builds the bar
/// only where it can.
pub(super) fn can_show(choice: ScrollBar, density: Density) -> bool {
    match choice {
        ScrollBar::Look => density == Density::Compact,
        ScrollBar::Always => true,
        ScrollBar::Never => false,
    }
}

/// The room a bar of `choice` takes beside the content at `density`, in dp across the axis: the
/// strip's width for a bar that stays, 0 for one that fades (it lies over the content) and where
/// none can show. It reads the theme only where a bar can show. Tracked.
pub(super) fn lasting_width(choice: ScrollBar, density: Density, source: ThemeSource) -> f32 {
    if !can_show(choice, density) {
        return 0.0;
    }
    let style = source.get().controls.scroll_bar;
    match choice.mode(&style) {
        Mode::Stays => style.thickness + 2.0 * style.inset,
        Mode::Fades => 0.0,
    }
}

/// Where the thumb lies along the axis, in dp from the viewport's start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Thumb {
    /// Where the thumb starts.
    pub(crate) start: f32,
    /// How long it is.
    pub(crate) length: f32,
    /// How far the thumb can travel: the track less the thumb.
    travel: f32,
    /// The scroll range: how far the content can scroll.
    max: f32,
    /// Where the track starts: the content inset at the viewport's start.
    lead: f32,
}

impl Thumb {
    /// The thumb for a viewport and content of these lengths, scrolled to `offset` (clamped into
    /// the range), or `None` when there is nothing to scroll or no room for a track. The track
    /// runs between the content inset's `lead` and `trail` (the bars over the content's ends),
    /// or along the whole viewport when they leave it no room.
    pub(crate) fn place(
        offset: f32,
        (viewport, content): (f32, f32),
        (lead, trail): (f32, f32),
        style: &ScrollBarStyle,
    ) -> Option<Thumb> {
        let max = content - viewport;
        let (lead, trail) = if viewport - lead - trail > 2.0 * style.inset {
            (lead, trail)
        } else {
            (0.0, 0.0)
        };
        let track = viewport - lead - trail - 2.0 * style.inset;
        // Half a dp is the scroll view's own edge tolerance: less than that does not scroll.
        if !(max > 0.5 && track > 0.0 && content.is_finite()) {
            return None;
        }
        // The thumb is the share of the content that shows clear of the bars: the box between
        // the insets, not the whole viewport (the content's length holds the insets too).
        let clear = viewport - lead - trail;
        let length = (track * clear / content).max(style.min_thumb).min(track);
        let travel = track - length;
        let share = if offset.is_finite() {
            (offset / max).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some(Thumb {
            start: lead + style.inset + travel * share,
            length,
            travel,
            max,
            lead,
        })
    }

    /// The share of its travel the thumb has gone, from 0 to 1.
    fn share(&self, inset: f32) -> f32 {
        if self.travel > 0.0 {
            ((self.start - self.lead - inset) / self.travel).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// The offset that puts the thumb `moved` dp past where a share `from` of its travel put it.
    fn offset_after(&self, from: f32, moved: f32) -> f32 {
        if self.travel <= 0.0 {
            return from * self.max;
        }
        (from + moved / self.travel).clamp(0.0, 1.0) * self.max
    }
}

/// What the bar reads from its view and acts on.
#[derive(Clone)]
pub(super) struct BarView {
    /// The viewport and its content.
    pub(super) viewport: ElementId,
    pub(super) content: ElementId,
    /// The offset the content is painted at.
    pub(super) shown: Signal<f32>,
    pub(super) horizontal: bool,
    /// What a thumb drag and a track click move.
    pub(super) control: Rc<Control>,
    /// The content inset: the track runs between its ends.
    pub(super) inset: Inset,
}

/// The view's lengths along the axis and its offset, read in a binding.
#[derive(Clone, Copy)]
struct Lengths {
    viewport: Signal<LayoutFrame>,
    content: Signal<LayoutFrame>,
    shown: Signal<f32>,
    horizontal: bool,
    inset: Inset,
}

impl Lengths {
    /// The content inset's two ends along the axis, tracked.
    fn ends(self) -> (f32, f32) {
        let room = self.inset.get();
        (room.start(), room.end())
    }

    /// The thumb now, for `style`. Tracked.
    fn thumb(self, style: &ScrollBarStyle) -> Option<Thumb> {
        let along = |f: LayoutFrame| if self.horizontal { f.w } else { f.h };
        Thumb::place(
            self.shown.get(),
            (along(self.viewport.get()), along(self.content.get())),
            self.ends(),
            style,
        )
    }

    /// Where the viewport's start lies in the bar's own dp: the offset, clamped into the range,
    /// so the thumb stays on the bar while the content is pulled past an edge.
    fn base(self, thumb: &Thumb) -> f32 {
        self.shown.get().clamp(0.0, thumb.max)
    }

    fn along(self, x: f32, y: f32) -> f32 {
        if self.horizontal { x } else { y }
    }
}

/// What the look draws for a bar that shows, resolved from the theme in the flush: the bar's
/// bindings read this instead of the theme.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drawn {
    style: ScrollBarStyle,
    mode: Mode,
    thumb: Rgba,
    track: Option<Rgba>,
    /// How far the hit area reaches inwards past the bar, to the look's smallest target.
    reach: f32,
}

/// The bar as it is drawn now: what the look draws, the thumb, how much of the bar shows, and
/// where the viewport's start lies in the bar's own dp.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    drawn: Drawn,
    thumb: Thumb,
    opacity: f32,
    base: f32,
}

/// The sizes of a bar that can show: its thumb's thickness and inset across, and the thumb's and
/// the track's lengths along. They follow the look and the view's lengths only, never the offset
/// or the fade, so a scroll, a wake and a fade lay nothing out.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sizes {
    thickness: f32,
    inset: f32,
    thumb: f32,
    track: f32,
}

/// What the bar's bindings and handlers share.
struct Bar {
    /// The bar's sizes, or `None` while there is nothing to scroll.
    sizes: Signal<Option<Sizes>>,
    /// What the look draws.
    drawn: Signal<Drawn>,
    /// The bar as drawn now, or `None` while it draws nothing.
    now: Signal<Option<Shown>>,
    lengths: Lengths,
    fade: Rc<Fade>,
}

impl Bar {
    /// The thumb, and how much of the bar shows, when it shows, from the bar's sources. Tracked.
    fn resolve_shown(&self) -> Option<Shown> {
        let drawn = self.drawn.get();
        let opacity = match drawn.mode {
            Mode::Fades if self.fade.shows() => self.fade.opacity(),
            Mode::Fades => return None,
            Mode::Stays => 1.0,
        };
        let thumb = self.lengths.thumb(&drawn.style)?;
        Some(Shown {
            drawn,
            thumb,
            opacity,
            base: self.lengths.base(&thumb),
        })
    }

    /// The thumb drawn now, with where it starts in the bar's own dp, when one is drawn.
    /// Untracked, for the handlers.
    fn hit_thumb(&self) -> Option<(ScrollBarStyle, Thumb, f32)> {
        let now = self.now.get_untracked()?;
        Some((now.drawn.style, now.thumb, now.base + now.thumb.start))
    }
}

/// What the look draws for `choice` now, written to a signal of the bar's own when it changes:
/// a look switch between a bar that fades and one that stays changes this, and rebuilds nothing.
fn follow_look(cx: &BuildCx, choice: ScrollBar) -> Signal<Drawn> {
    let source = theme_source(cx);
    let drawn = signal(untrack(|| resolve(choice, source)));
    effect(move || {
        let now = resolve(choice, source);
        if drawn.get_untracked() != now {
            drawn.set(now);
        }
    });
    drawn
}

fn resolve(choice: ScrollBar, source: ThemeSource) -> Drawn {
    let theme = source.get();
    let style = theme.controls.scroll_bar;
    Drawn {
        style,
        mode: choice.mode(&style),
        thumb: theme.colors.get(style.thumb_role),
        track: style.track_role.map(|role| theme.colors.get(role)),
        reach: (theme.controls.min_target - style.thickness - 2.0 * style.inset).max(0.0),
    }
}

/// Builds the bar of a view for `choice`, which is not [`ScrollBar::Never`]. The element is the
/// content's last child.
pub(super) fn build(cx: &mut BuildCx, choice: ScrollBar, view: BarView) -> ElementId {
    let bar = Rc::new(Bar {
        drawn: follow_look(cx, choice),
        sizes: signal(None),
        now: signal(None),
        lengths: Lengths {
            viewport: cx.frame_signal(view.viewport),
            content: cx.frame_signal(view.content),
            shown: view.shown,
            horizontal: view.horizontal,
            inset: view.inset,
        },
        fade: Fade::new(),
    });
    let (e, thumb) = build_parts(cx, &bar);
    place_at_end(cx, e, &bar);
    // Hidden from accessibility services, which scroll the view itself. Hidden, it is out of the
    // focus order too, where its tap handler alone would make it a stop.
    cx.bind_semantics(e, || Semantics {
        role: Role::Group,
        hidden: true,
        ..Semantics::default()
    });
    cx.set_cursor(e, Cursor::Default);
    let through = Rc::clone(&bar);
    cx.bind_pass_through(e, move || through.now.get().is_none());
    let hovered = Rc::clone(&bar);
    cx.on_hover_change(e, move |inside| hovered.fade.hover(inside));
    page_on_click(cx, e, &bar, Rc::clone(&view.control));
    drag_thumb(cx, thumb, &bar, view.control);
    wake_on_scroll(&bar);
    follow_thumb(&bar);
    follow_sizes(&bar);
    e
}

/// The bar's three elements: the strip along the content's end edge, which takes the pointer; the
/// track, as long as the box between the content inset's ends, which the strip moves to where the
/// viewport shows; and the
/// thumb, which the track moves along to its place. Their bindings all run at the build, and a
/// scroll changes only the two transforms: it repaints the bar and never lays it out. Returns the
/// strip and the thumb.
fn build_parts(cx: &mut BuildCx, bar: &Rc<Bar>) -> (ElementId, ElementId) {
    let (strip, track, thumb) = (cx.element(), cx.element(), cx.element());
    cx.set_children(strip, &[track]);
    cx.set_children(track, &[thumb]);
    // The track has no handler: what reaches it goes to the strip. The thumb takes a drag while
    // it shows, and lets it through while it does not.
    cx.set_pass_through(track, true);
    let (now, horizontal) = (bar.now, bar.lengths.horizontal);
    cx.bind_pass_through(thumb, move || now.get().is_none());
    let along = move |dp: f32| {
        if horizontal {
            Transform::translate(dp, 0.0)
        } else {
            Transform::translate(0.0, dp)
        }
    };
    cx.bind_transform(strip, move || along(now.get().map_or(0.0, |n| n.base)));
    cx.bind_transform(track, move || {
        along(now.get().map_or(0.0, |n| n.thumb.start))
    });
    lay_out_track(cx, track, bar);
    lay_out_thumb(cx, thumb, bar);
    cx.bind_visual(track, move || {
        let fill = now
            .get()
            .and_then(|n| n.drawn.track.map(|color| faded(color, n.opacity)));
        Visual::default().background(fill)
    });
    cx.bind_visual(thumb, move || match now.get() {
        Some(n) => Visual::default()
            .background(faded(n.drawn.thumb, n.opacity))
            .radii([n.drawn.style.thickness / 2.0; 4]),
        None => Visual::default(),
    });
    (strip, thumb)
}

/// The track: across the whole strip, as long as the box between the content inset's ends (the
/// whole viewport when they leave it no room), from the strip's start. Its length
/// comes from the bar's sizes, not from the viewport's frame, so a bar that cannot show follows
/// none of the view's sizes.
fn lay_out_track(cx: &mut BuildCx, track: ElementId, bar: &Rc<Bar>) {
    let (sizes, horizontal) = (bar.sizes, bar.lengths.horizontal);
    cx.bind_layout(track, move || {
        let length = sizes.get().map_or(0.0, |z| z.track);
        let edge = Some(0.0);
        let (inset, width, height) = if horizontal {
            let inset = Offsets {
                start: edge,
                top: edge,
                bottom: edge,
                ..Offsets::default()
            };
            (inset, Dimension::Dp(length), Dimension::Auto)
        } else {
            let inset = Offsets {
                top: edge,
                start: edge,
                end: edge,
                ..Offsets::default()
            };
            (inset, Dimension::Auto, Dimension::Dp(length))
        };
        LayoutStyle {
            position: Position::Absolute,
            inset,
            width,
            height,
            ..LayoutStyle::default()
        }
    });
}

/// The thumb: `inset` from the strip's outer edge across it, at the track's start, the thumb's
/// thickness across and its length along, from the bar's sizes: a scroll, a wake and a fade lay
/// out nothing.
fn lay_out_thumb(cx: &mut BuildCx, thumb: ElementId, bar: &Rc<Bar>) {
    let (sizes, horizontal) = (bar.sizes, bar.lengths.horizontal);
    cx.bind_layout(thumb, move || {
        let (thickness, inset, length) = sizes
            .get()
            .map_or((0.0, 0.0, 0.0), |z| (z.thickness, z.inset, z.thumb));
        let (inset, width, height) = if horizontal {
            let inset = Offsets {
                start: Some(0.0),
                top: Some(inset),
                ..Offsets::default()
            };
            (inset, length, thickness)
        } else {
            let inset = Offsets {
                top: Some(0.0),
                start: Some(inset),
                ..Offsets::default()
            };
            (inset, thickness, length)
        };
        LayoutStyle {
            position: Position::Absolute,
            inset,
            width: Dimension::Dp(width),
            height: Dimension::Dp(height),
            ..LayoutStyle::default()
        }
    });
    // Across the axis it takes the pointer over the strip's whole width and the strip's reach
    // inwards, as the strip does.
    let drawn = bar.drawn;
    cx.bind_hit_outset(thumb, move || {
        let d = drawn.get();
        let (outer, inner) = (d.style.inset, d.style.inset + d.reach);
        if horizontal {
            Edges {
                top: inner,
                bottom: outer,
                ..Edges::default()
            }
        } else {
            Edges {
                start: inner,
                end: outer,
                ..Edges::default()
            }
        }
    });
}

/// Lays the bar along the content's end edge (its bottom edge when it scrolls sideways), the
/// thumb's thickness and its insets across, and makes it hit over the look's smallest target.
fn place_at_end(cx: &mut BuildCx, e: ElementId, bar: &Rc<Bar>) {
    let (drawn, horizontal) = (bar.drawn, bar.lengths.horizontal);
    cx.bind_layout(e, move || {
        let style = drawn.get().style;
        let across = Dimension::Dp(style.thickness + 2.0 * style.inset);
        let edge = Some(0.0);
        let (inset, width, height) = if horizontal {
            let inset = Offsets {
                start: edge,
                end: edge,
                bottom: edge,
                ..Offsets::default()
            };
            (inset, Dimension::Auto, across)
        } else {
            let inset = Offsets {
                top: edge,
                bottom: edge,
                end: edge,
                ..Offsets::default()
            };
            (inset, across, Dimension::Auto)
        };
        LayoutStyle {
            position: Position::Absolute,
            inset,
            width,
            height,
            ..LayoutStyle::default()
        }
    });
    cx.bind_hit_outset(e, move || {
        let reach = drawn.get().reach;
        if horizontal {
            Edges {
                top: reach,
                ..Edges::default()
            }
        } else {
            Edges {
                start: reach,
                ..Edges::default()
            }
        }
    });
}

/// A click on the track before the thumb pages back, and one after it pages forward.
fn page_on_click(cx: &mut BuildCx, e: ElementId, bar: &Rc<Bar>, control: Rc<Control>) {
    let bar = Rc::clone(bar);
    cx.on_tap_at(e, move |x, y| {
        let Some((_, thumb, at)) = bar.hit_thumb() else {
            return;
        };
        let along = bar.lengths.along(x, y);
        if along < at {
            control.page(ScrollStep::Back);
        } else if along > at + thumb.length {
            control.page(ScrollStep::Forward);
        }
    });
}

/// A drag on the thumb moves it, and the content with it: the thumb follows the pointer along its
/// travel. The handler is on the thumb alone, so a drag that starts on the track beside it reaches
/// the viewport's own pan and scrolls the view as a drag on the content does.
fn drag_thumb(cx: &mut BuildCx, thumb: ElementId, bar: &Rc<Bar>, control: Rc<Control>) {
    let bar = Rc::clone(bar);
    let axis = if bar.lengths.horizontal {
        Axis::Horizontal
    } else {
        Axis::Vertical
    };
    // The share of its travel the thumb had gone when the drag started.
    let mut from: Option<f32> = None;
    cx.on_pan(thumb, axis, move |event: PanEvent| {
        let moved = bar.lengths.along(event.dx, event.dy) / event.zoom;
        match event.phase {
            PanPhase::Start => {
                from = bar
                    .hit_thumb()
                    .map(|(style, thumb, _)| thumb.share(style.inset));
                if from.is_some() {
                    bar.fade.drag(true);
                }
            }
            PanPhase::Update | PanPhase::End => {
                let Some(share) = from else { return };
                if let Some(Shown { thumb, .. }) = bar.now.get_untracked() {
                    control.jump_to(thumb.offset_after(share, moved));
                }
                if event.phase == PanPhase::End {
                    from = None;
                    bar.fade.drag(false);
                }
            }
            // `Cancel`, and a phase added later: the drag ends where it is.
            _ => {
                if from.take().is_some() {
                    bar.fade.drag(false);
                }
            }
        }
    });
}

/// Works out the bar's sizes whenever the look or the view's lengths change, in the flush.
fn follow_sizes(bar: &Rc<Bar>) {
    let bar = Rc::clone(bar);
    effect(move || {
        let style = bar.drawn.get().style;
        let length = |f: LayoutFrame| bar.lengths.along(f.w, f.h);
        let viewport = length(bar.lengths.viewport.get());
        let lengths = (viewport, length(bar.lengths.content.get()));
        let sizes = Thumb::place(0.0, lengths, bar.lengths.ends(), &style).map(|thumb| Sizes {
            thickness: style.thickness,
            inset: style.inset,
            thumb: thumb.length,
            track: thumb.travel + thumb.length + 2.0 * style.inset,
        });
        if bar.sizes.get_untracked() != sizes {
            bar.sizes.set(sizes);
        }
    });
}

/// Works out the bar as drawn whenever its sources change, in the flush: the bar's bindings and
/// handlers read the result.
fn follow_thumb(bar: &Rc<Bar>) {
    let bar = Rc::clone(bar);
    effect(move || {
        let now = bar.resolve_shown();
        if bar.now.get_untracked() != now {
            bar.now.set(now);
        }
    });
}

/// A fading bar shows in full each time the view moves, and fades once it stops.
fn wake_on_scroll(bar: &Rc<Bar>) {
    let bar = Rc::clone(bar);
    let last = std::cell::Cell::new(bar.lengths.shown.get_untracked());
    effect(move || {
        let fades = bar.drawn.get().mode == Mode::Fades;
        // The offset is followed only while the bar fades, so a bar that never fades costs a
        // scrolling view nothing here.
        let offset = if fades {
            bar.lengths.shown.get()
        } else {
            bar.lengths.shown.get_untracked()
        };
        if last.replace(offset).to_bits() != offset.to_bits() && fades {
            bar.fade.wake();
        }
    });
}
