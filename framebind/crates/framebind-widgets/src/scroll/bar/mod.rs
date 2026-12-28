//! A scroll view's bar: a thumb whose drag scrolls the view, on a track whose clicks page it.
//!
//! The bar is a strip along the content's end edge with the track and the thumb inside. A scroll
//! changes two transforms, one that keeps the track in the viewport and one that places the thumb,
//! and never the layout. The bar uses element visuals and no canvas, because a canvas's first
//! repaint would add a reactive node.

mod fade;

use std::cell::Cell;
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ScrollBar {
    /// As the look says at `Density::Compact`: a bar that fades after scrolling or one that stays
    /// ([`ScrollBarStyle`]). None at `Density::Touch`.
    #[default]
    Look,
    /// A bar that stays, at every density.
    Always,
    /// No bar.
    Never,
}

/// How a visible bar behaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Lies over the content and fades after scrolling.
    Fades,
    /// Stays beside the content while there is something to scroll.
    Stays,
}

impl ScrollBar {
    fn mode(self, style: &ScrollBarStyle) -> Mode {
        match self {
            ScrollBar::Look if style.fades => Mode::Fades,
            _ => Mode::Stays,
        }
    }
}

/// Whether the view builds a bar for `choice` at `density`.
pub(super) fn can_show(choice: ScrollBar, density: Density) -> bool {
    match choice {
        ScrollBar::Look => density == Density::Compact,
        ScrollBar::Always => true,
        ScrollBar::Never => false,
    }
}

/// The width in dp that a bar which stays takes beside the content, and 0 for any other. Tracked.
/// It reads the theme only where a bar can show.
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

/// In dp along the axis, from the viewport's start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Thumb {
    pub(crate) start: f32,
    pub(crate) length: f32,
    /// How far the thumb can move.
    travel: f32,
    /// How far the content can scroll.
    max: f32,
    /// The start of the track: the content inset there.
    lead: f32,
}

impl Thumb {
    /// The thumb at `offset`, or `None` when there is nothing to scroll or no room for a track. The
    /// track runs between the content insets `lead` and `trail`, or along the whole viewport when
    /// they leave it no room.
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
        // The scroll view ignores a range of half a dp too.
        if !(max > 0.5 && track > 0.0 && content.is_finite()) {
            return None;
        }
        // The content's length includes the insets, so the thumb stands for the part of the
        // viewport between them.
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

    /// The share of its travel that the thumb has gone.
    fn share(&self, inset: f32) -> f32 {
        if self.travel > 0.0 {
            ((self.start - self.lead - inset) / self.travel).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// The offset after a drag of `moved` dp that began at the share `from`.
    fn offset_after(&self, from: f32, moved: f32) -> f32 {
        if self.travel <= 0.0 {
            return from * self.max;
        }
        (from + moved / self.travel).clamp(0.0, 1.0) * self.max
    }
}

/// What the bar needs from its view.
#[derive(Clone)]
pub(super) struct BarView {
    pub(super) viewport: ElementId,
    pub(super) content: ElementId,
    /// The offset that is painted.
    pub(super) shown: Signal<f32>,
    pub(super) horizontal: bool,
    /// Moved by a drag of the thumb and a click on the track.
    pub(super) control: Rc<Control>,
    pub(super) inset: Inset,
}

#[derive(Clone, Copy)]
struct Lengths {
    viewport: Signal<LayoutFrame>,
    content: Signal<LayoutFrame>,
    shown: Signal<f32>,
    horizontal: bool,
    inset: Inset,
}

impl Lengths {
    /// Tracked.
    fn ends(self) -> (f32, f32) {
        let room = self.inset.get();
        (room.start(), room.end())
    }

    /// Tracked.
    fn thumb(self, style: &ScrollBarStyle) -> Option<Thumb> {
        let along = |f: LayoutFrame| if self.horizontal { f.w } else { f.h };
        Thumb::place(
            self.shown.get(),
            (along(self.viewport.get()), along(self.content.get())),
            self.ends(),
            style,
        )
    }

    /// The viewport's start in the bar's own dp. Clamped into the range, so the thumb stays on the
    /// bar while the content is pulled past an edge.
    fn base(self, thumb: &Thumb) -> f32 {
        self.shown.get().clamp(0.0, thumb.max)
    }

    fn along(self, x: f32, y: f32) -> f32 {
        if self.horizontal { x } else { y }
    }
}

/// What the look draws. Bindings read this and not the theme.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drawn {
    style: ScrollBarStyle,
    mode: Mode,
    thumb: Rgba,
    track: Option<Rgba>,
    /// How far the hit area reaches inwards past the bar.
    reach: f32,
}

/// The bar as it is drawn now.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    drawn: Drawn,
    thumb: Thumb,
    opacity: f32,
    base: f32,
}

/// The bar's sizes, apart from [`Shown`] so that a scroll and a fade cause no layout.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sizes {
    thickness: f32,
    inset: f32,
    thumb: f32,
    track: f32,
}

struct Bar {
    /// `None` while there is nothing to scroll.
    sizes: Signal<Option<Sizes>>,
    drawn: Signal<Drawn>,
    /// `None` while the bar draws nothing.
    now: Signal<Option<Shown>>,
    lengths: Lengths,
    fade: Rc<Fade>,
}

impl Bar {
    /// Tracked.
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

    /// The visible thumb and where it starts in the bar's own dp. Untracked, for the handlers.
    fn hit_thumb(&self) -> Option<(ScrollBarStyle, Thumb, f32)> {
        let now = self.now.get_untracked()?;
        Some((now.drawn.style, now.thumb, now.base + now.thumb.start))
    }
}

/// Follows what the look draws. A switch between a bar that fades and one that stays rebuilds
/// nothing.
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

/// Builds the bar as the content's last child. `choice` is not [`ScrollBar::Never`].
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
    // Screen readers scroll the view itself. Hidden, the bar is no focus stop either, which its tap
    // handler would make it.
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

/// Builds the strip, the track and the thumb. Returns the strip and the thumb.
fn build_parts(cx: &mut BuildCx, bar: &Rc<Bar>) -> (ElementId, ElementId) {
    let (strip, track, thumb) = (cx.element(), cx.element(), cx.element());
    cx.set_children(strip, &[track]);
    cx.set_children(track, &[thumb]);
    // What reaches the track goes to the strip.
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

/// The track's length comes from the bar's sizes, so a bar that cannot show does not follow the
/// view's.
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
    // Across the axis the thumb is hit as far as the strip is.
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

/// Lays the bar along the content's end edge, hit over the look's smallest target.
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

/// The thumb follows the pointer, and the content the thumb. A drag that starts on the track beside
/// it scrolls the view as a drag on the content does.
fn drag_thumb(cx: &mut BuildCx, thumb: ElementId, bar: &Rc<Bar>, control: Rc<Control>) {
    let bar = Rc::clone(bar);
    let axis = if bar.lengths.horizontal {
        Axis::Horizontal
    } else {
        Axis::Vertical
    };
    // The thumb's share when the drag started.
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
            // `Cancel` and any later phase end the drag where it is.
            _ => {
                if from.take().is_some() {
                    bar.fade.drag(false);
                }
            }
        }
    });
}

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

fn follow_thumb(bar: &Rc<Bar>) {
    let bar = Rc::clone(bar);
    effect(move || {
        let now = bar.resolve_shown();
        if bar.now.get_untracked() != now {
            bar.now.set(now);
        }
    });
}

/// Shows a fading bar each time the view moves.
fn wake_on_scroll(bar: &Rc<Bar>) {
    let bar = Rc::clone(bar);
    let last = Cell::new(bar.lengths.shown.get_untracked());
    effect(move || {
        let fades = bar.drawn.get().mode == Mode::Fades;
        // A bar that never fades does not subscribe to the offset.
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
