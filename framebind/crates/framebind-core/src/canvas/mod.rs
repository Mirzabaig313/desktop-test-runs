//! The canvas element ([`BuildCx::canvas`](crate::BuildCx::canvas)) and the [`Painter`] its
//! callback draws with.
//!
//! The callback runs inside the paint walk, where no effect may run. A [`Tracker`] collects the
//! signals it reads, and a change to one of them marks the tree for a repaint, never for a layout.
//! A canvas that is skipped because it is clipped or faded out keeps the reads of its last paint
//! until one of them changes. That asks for one frame, and nothing more until the canvas is painted
//! again.

use framebind_layout::LayoutFrame;
use framebind_render::color::Rgba;
use framebind_render::geometry::Rect;
use framebind_render::scene::{Line, Picture, Quad, Scene, Shadow};
use framebind_text::{IconData, TextLayout, TextPainter, TextStyle, TextTurn};

use crate::element::{TextAdjust, wipe};
use crate::image::cache::{Drawn, ImageCache, ask_for};
#[cfg(debug_assertions)]
use crate::reactive::reads_below;
use crate::reactive::{Scope, Tracker, read_only, untrack};
use crate::style::{ShadowStyle, fade, length, offset};
use crate::view::{Image, ImageFit, fit_picture};
use crate::warnings::{Warnings, warn};

/// The most points [`Painter::polyline`] draws. It ignores the rest.
pub const MAX_POLYLINE_POINTS: usize = 4096;

/// The most `char`s [`Painter::text`] and [`Painter::measure_text`] use of one text. They ignore
/// the rest.
pub const MAX_PAINTER_TEXT_CHARS: usize = 4096;

/// The most [`Painter::text`] and [`Painter::measure_text`] calls in one paint of a canvas. Later
/// calls draw nothing and measure `(0.0, 0.0)`, and the canvas raises one `CanvasTextsCut`
/// [warning](crate::App::take_warnings).
pub const MAX_PAINTER_TEXTS: usize = 256;

const TEXTS_CUT: &str = "CanvasTextsCut";

/// The most [`Painter::image`] calls in one paint of a canvas. Later calls draw nothing, and the
/// canvas raises one `CanvasImagesCut` [warning](crate::App::take_warnings).
pub const MAX_PAINTER_IMAGES: usize = 64;

const IMAGES_CUT: &str = "CanvasImagesCut";

/// How many earlier text calls of the same paint are searched for a layout to share, such as that
/// of a label measured and then drawn.
const TEXT_LOOK_BACK: usize = 8;

const TRANSPARENT: Rgba = Rgba(0, 0, 0, 0);

const PAINT_CALLBACK: &str = "a canvas's paint callback (it runs inside the paint walk)";

/// A rectangle in dp for the [`Painter`], measured from the canvas's top-left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct PaintRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl PaintRect {
    /// A rectangle at `(x, y)`, `w` wide and `h` tall.
    #[must_use]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> PaintRect {
        PaintRect { x, y, w, h }
    }
}

/// Takes the numbers over unchanged. A layout frame is measured from its parent, so move it by the
/// canvas's position to draw it where that element is.
impl From<LayoutFrame> for PaintRect {
    fn from(f: LayoutFrame) -> PaintRect {
        PaintRect::new(f.x, f.y, f.w, f.h)
    }
}

/// Draws into a canvas element's box (see [`BuildCx::canvas`](crate::BuildCx::canvas)).
///
/// Coordinates and sizes are in dp from the top-left corner of the border box. Padding does not
/// move them. Drawing is clipped to the box and follows the element's [`Visual::opacity`] and the
/// opacities and [transforms](crate::BuildCx::bind_transform) of its ancestors. Later calls draw
/// over earlier ones.
///
/// Resolve theme colours inside the callback, by reading [`Env::dark`](crate::Env::dark) there, so
/// that a theme switch repaints the canvas.
///
/// No method panics on bad geometry. A value that is not finite, a negative size, radius or blur, a
/// line width of 0 or less and a fully transparent colour draw nothing. Finite values are limited
/// to ±[`MAX_DP`](crate::MAX_DP).
///
/// A paint that repeats the last one does not allocate: text layouts and pictures are kept.
///
/// [`Visual::opacity`]: crate::Visual::opacity
///
/// ```
/// use framebind_core::{
///     BuildCx, Dimension, ElementId, LayoutStyle, PaintRect, Painter, Rgba, View,
/// };
///
/// /// A dot of 8 dp.
/// fn dot(color: Rgba) -> impl View {
///     move |cx: &mut BuildCx| -> ElementId {
///         let style = LayoutStyle {
///             width: Dimension::Dp(8.0),
///             height: Dimension::Dp(8.0),
///             ..LayoutStyle::default()
///         };
///         cx.canvas(style, move |painter: &mut Painter<'_>| {
///             let (width, height) = painter.size();
///             let all = PaintRect::new(0.0, 0.0, width, height);
///             painter.fill_rect(all, [width / 2.0; 4], color);
///         })
///     }
/// }
/// ```
pub struct Painter<'a> {
    scene: &'a mut Scene,
    text: &'a mut TextPainter,
    texts: &'a mut Texts,
    images: &'a mut ImageCache,
    warnings: &'a Warnings,
    /// The [`Painter::image`] calls of this paint.
    pictures: u8,
    pictures_warned: &'a mut bool,
    adjust: TextAdjust,
    /// The box's top-left divided by the zoom, so that `(origin + local) * scale` is where a point
    /// is drawn.
    origin: (f32, f32),
    size: (f32, f32),
    /// Physical px per dp, the zoom of the ancestors' transforms included.
    scale: f32,
    opacity: f32,
    /// The canvas is marked as a secret or lies in one, and so do its pictures.
    secret: bool,
    /// Sensitive text is laid out but not drawn, so none of its glyphs reaches the atlas.
    hide_secrets: bool,
}

/// Leaves out what is drawn, which can be a secret.
impl std::fmt::Debug for Painter<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Painter")
            .field("size", &self.size)
            .field("scale", &self.scale)
            .finish_non_exhaustive()
    }
}

impl Painter<'_> {
    /// The box's size in dp, `(width, height)`.
    #[must_use]
    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    /// Fills `rect`. `radii` are the corner radii in dp: top-left, top-right, bottom-right,
    /// bottom-left.
    pub fn fill_rect(&mut self, rect: PaintRect, radii: [f32; 4], color: Rgba) {
        let (Some(bounds), Some(radii), Some(fill)) =
            (self.rect(rect), self.radii(radii), self.color(color))
        else {
            return;
        };
        self.scene.push_quad(Quad {
            bounds,
            radii,
            fill,
            border_width: 0.0,
            border: TRANSPARENT,
        });
    }

    /// Strokes the outline of `rect` with a line `width` dp wide, drawn inside the rectangle like
    /// an element's border.
    pub fn stroke_rect(&mut self, rect: PaintRect, radii: [f32; 4], width: f32, color: Rgba) {
        let (Some(bounds), Some(radii), Some(width), Some(border)) = (
            self.rect(rect),
            self.radii(radii),
            self.width(width),
            self.color(color),
        ) else {
            return;
        };
        self.scene.push_quad(Quad {
            bounds,
            radii,
            fill: TRANSPARENT,
            border_width: width,
            border,
        });
    }

    /// Draws a straight line `width` dp wide with round caps. A line of zero length is a dot.
    pub fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: Rgba) {
        let (Some(from), Some(to), Some(width), Some(color)) = (
            self.point(from),
            self.point(to),
            self.width(width),
            self.color(color),
        ) else {
            return;
        };
        self.scene.push_line(Line {
            from,
            to,
            width,
            color,
        });
    }

    /// Joins `points` in order with round joins, up to [`MAX_POLYLINE_POINTS`] points. A segment
    /// with an end that is not finite is left out. In a translucent colour the joins show darker,
    /// because they are drawn twice.
    pub fn polyline(&mut self, points: &[(f32, f32)], width: f32, color: Rgba) {
        let (Some(width), Some(color)) = (self.width(width), self.color(color)) else {
            return;
        };
        let points = &points[..points.len().min(MAX_POLYLINE_POINTS)];
        for pair in points.windows(2) {
            if let (Some(from), Some(to)) = (self.point(pair[0]), self.point(pair[1])) {
                self.scene.push_line(Line {
                    from,
                    to,
                    width,
                    color,
                });
            }
        }
    }

    /// Draws a drop shadow of `rect`, like an element's [`Visual::shadow`](crate::Visual::shadow).
    /// `radius` is the radius of all four corners in dp. Draw the shadow before the shape it
    /// belongs to.
    pub fn shadow(&mut self, rect: PaintRect, radius: f32, style: ShadowStyle) {
        let (Some(bounds), Some(radius), Some(color)) = (
            self.rect(rect),
            self.radius(radius),
            self.color(style.color),
        ) else {
            return;
        };
        if !style.dy.is_finite() || !style.blur.is_finite() || style.blur < 0.0 {
            return;
        }
        let s = self.scale;
        self.scene.push_shadow(Shadow {
            bounds: Rect {
                y: offset(bounds.y / s + offset(style.dy)) * s,
                ..bounds
            },
            radius,
            blur: length(style.blur) * s,
            color,
        });
    }

    /// Draws `text` on one line, with the top-left corner of the line box at `at`. A line break
    /// ends the text with an ellipsis. The text follows the user's font scale and bold-text
    /// setting. At most [`MAX_PAINTER_TEXT_CHARS`] `char`s are drawn.
    ///
    /// The canvas keeps the layout for the next paint, by call order, for the first
    /// [`MAX_PAINTER_TEXTS`] text calls. Its copy of a [`TextStyle::sensitive`] text is wiped when
    /// it is replaced or dropped, and the text painter caches none of it.
    pub fn text(&mut self, text: &str, at: (f32, f32), style: &TextStyle, color: Rgba) {
        // Taken first, so that a call that draws nothing does not shift the slots of later calls.
        let Some(slot) = self.texts.take_slot() else {
            return;
        };
        let (Some(at), Some(color)) = (self.point(at), self.color(color)) else {
            return;
        };
        let mut turn = self.texts.slots[slot].1;
        if let Some(layout) = self.texts.layout(slot, self.text, text, style, self.adjust)
            && !(self.hide_secrets && style.sensitive)
        {
            let at = (at[0], at[1]);
            self.text
                .draw_text_layout(self.scene, layout, at, 1.0, color, &mut turn);
        }
        self.texts.slots[slot].1 = turn;
    }

    /// The size in dp that [`Painter::text`] draws `text` at: `(width, line height)`. Draw at `x -
    /// width / 2.0` to centre a label on `x`.
    ///
    /// A text drawn with the same style within the next 8 text calls shares the layout made here.
    /// An empty text and a font size that is not positive and finite measure `(0.0, 0.0)`, and so
    /// do calls past [`MAX_PAINTER_TEXTS`].
    pub fn measure_text(&mut self, text: &str, style: &TextStyle) -> (f32, f32) {
        let Some(slot) = self.texts.take_slot() else {
            return (0.0, 0.0);
        };
        match self.texts.layout(slot, self.text, text, style, self.adjust) {
            Some(layout) => (layout.width / self.scale, layout.line_px / self.scale),
            None => (0.0, 0.0),
        }
    }

    /// Draws `icon` in `color`, centred in `rect` and as large as its shorter side. An icon that is
    /// too large for the glyph atlas or has malformed path data draws nothing and raises one
    /// [warning](crate::App::take_warnings).
    pub fn icon(&mut self, icon: IconData, rect: PaintRect, color: Rgba) {
        let (Some(bounds), Some(color)) = (self.rect(rect), self.color(color)) else {
            return;
        };
        crate::icon::draw(self.scene, self.text, &icon, bounds, 1.0, color);
    }

    /// Draws `image` fitted into `rect`, with corner `radii` in dp.
    ///
    /// The first draw decodes the image off the UI thread, at about the size of `rect` in px. Until
    /// the picture is ready, and when it fails, nothing is drawn. The canvas is painted again when
    /// it arrives. At opacity 0 the callback does not run, so a canvas that is faded out loads no
    /// pictures.
    ///
    /// Glass over the canvas shows the picture blurred. Mark the canvas of a secret picture with
    /// [`mark_secret`](crate::BuildCx::mark_secret).
    ///
    /// At most [`MAX_PAINTER_IMAGES`] calls of one paint draw.
    pub fn image(&mut self, image: &Image, rect: PaintRect, radii: [f32; 4], fit: ImageFit) {
        // Counted first, so that a call that draws nothing counts too.
        if !self.take_picture() {
            return;
        }
        let (Some(bounds), Some(radii)) = (self.rect(rect), self.radii(radii)) else {
            return;
        };
        if !(bounds.w > 0.0 && bounds.h > 0.0) {
            return;
        }
        let cover = fit == ImageFit::Cover;
        let ask = ask_for(bounds.w, bounds.h);
        let found = self.images.draw(image.handle(), ask, cover, self.warnings);
        let Drawn::Shown(picture) = found else {
            return;
        };
        let opacity = (self.opacity * 255.0).round().clamp(0.0, 255.0) as u8;
        if opacity == 0 {
            return;
        }
        let texels = (picture.width_px as f32, picture.height_px as f32);
        let (bounds, uv) = fit_picture(fit, bounds, texels);
        self.scene.push_picture(Picture {
            bounds,
            uv,
            radii,
            opacity,
            texture: picture.slot,
            generation: picture.generation,
            opaque: picture.opaque,
            secret: self.secret,
        });
    }

    /// False past [`MAX_PAINTER_IMAGES`].
    fn take_picture(&mut self) -> bool {
        if usize::from(self.pictures) >= MAX_PAINTER_IMAGES {
            if !*self.pictures_warned {
                *self.pictures_warned = true;
                warn(IMAGES_CUT, 1);
            }
            return false;
        }
        self.pictures += 1;
        true
    }

    /// Runs `f` with its drawing clipped to `rect`. Coordinates stay those of the canvas. `f` does
    /// not run when `rect` has a value that is not finite or a negative size.
    pub fn with_clip(&mut self, rect: PaintRect, f: impl FnOnce(&mut Painter<'_>)) {
        let Some(clip) = self.rect(rect) else {
            return;
        };
        self.scene.push_clip(clip);
        f(self);
        self.scene.pop_clip();
    }

    /// To physical px in the window, as the next methods do. `None` for a value that cannot be
    /// drawn.
    fn rect(&self, r: PaintRect) -> Option<Rect> {
        let finite = [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite());
        if !finite || r.w < 0.0 || r.h < 0.0 {
            return None;
        }
        let s = self.scale;
        Some(Rect {
            x: offset(self.origin.0 + offset(r.x)) * s,
            y: offset(self.origin.1 + offset(r.y)) * s,
            w: length(r.w) * s,
            h: length(r.h) * s,
        })
    }

    fn point(&self, (x, y): (f32, f32)) -> Option<[f32; 2]> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let s = self.scale;
        Some([
            offset(self.origin.0 + offset(x)) * s,
            offset(self.origin.1 + offset(y)) * s,
        ])
    }

    fn radii(&self, radii: [f32; 4]) -> Option<[f32; 4]> {
        radii
            .iter()
            .all(|r| r.is_finite() && *r >= 0.0)
            .then(|| radii.map(|r| length(r) * self.scale))
    }

    fn radius(&self, radius: f32) -> Option<f32> {
        (radius.is_finite() && radius >= 0.0).then(|| length(radius) * self.scale)
    }

    fn width(&self, width: f32) -> Option<f32> {
        (width.is_finite() && width > 0.0).then(|| length(width) * self.scale)
    }

    /// `c` with the opacity applied. `None` when it is fully transparent.
    fn color(&self, c: Rgba) -> Option<Rgba> {
        let c = fade(c, self.opacity);
        (c.3 > 0).then_some(c)
    }
}

pub(crate) type PaintFn = Box<dyn Fn(&mut Painter<'_>)>;

pub(crate) struct Canvas {
    paint: PaintFn,
    /// `None` when the element had no live scope.
    tracker: Option<Tracker>,
    /// Owns the tracker and what the callback creates. It lies inside the element's scope.
    binding: Option<Scope>,
    /// For the check that the callback reads no signal the element outlives.
    #[cfg(debug_assertions)]
    scope: Option<Scope>,
    texts: Texts,
    pictures_warned: bool,
}

pub(crate) struct Place {
    /// The box's top-left in dp, divided by its zoom.
    pub origin: (f32, f32),
    /// The laid-out size in dp.
    pub size: (f32, f32),
    /// Physical px per dp, times the zoom.
    pub scale: f32,
    pub opacity: f32,
    pub adjust: TextAdjust,
    pub secret: bool,
    pub hide_secrets: bool,
}

impl Canvas {
    /// `scope` is the element's. `tracking` is the tracker and the scope that owns it.
    pub fn new(paint: PaintFn, scope: Option<Scope>, tracking: Option<(Scope, Tracker)>) -> Self {
        #[cfg(not(debug_assertions))]
        let _ = scope;
        Canvas {
            paint,
            tracker: tracking.map(|(_, t)| t),
            binding: tracking.map(|(s, _)| s),
            #[cfg(debug_assertions)]
            scope,
            texts: Texts::default(),
            pictures_warned: false,
        }
    }

    /// Runs the callback. The caller clips to the box. Must run inside the runtime.
    pub fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut TextPainter,
        (images, warnings): (&mut ImageCache, &Warnings),
        place: Place,
    ) {
        let (tracker, binding) = (self.tracker, self.binding);
        #[cfg(debug_assertions)]
        let scope = self.scope;
        self.texts.begin();
        let mut painter = Painter {
            scene,
            text,
            texts: &mut self.texts,
            images,
            warnings,
            pictures: 0,
            pictures_warned: &mut self.pictures_warned,
            adjust: place.adjust,
            origin: place.origin,
            size: place.size,
            scale: place.scale,
            opacity: place.opacity,
            secret: place.secret,
            hide_secrets: place.hide_secrets,
        };
        let paint = &self.paint;
        let mut run = || read_only(PAINT_CALLBACK, || paint(&mut painter));
        match tracker {
            Some(t) => t.track(binding, || {
                run();
                // Otherwise the next paint reads a disposed signal and panics.
                #[cfg(debug_assertions)]
                debug_assert!(
                    !scope.is_some_and(|s| s.is_alive() && reads_below(s)),
                    "a canvas's paint callback read a signal that its element outlives (made \
                     in a scope below the element's): it would panic once that scope goes"
                );
            }),
            None => untrack(run),
        }
        self.texts.finish();
        #[cfg(test)]
        STATS.with(|s| {
            let mut now = s.get();
            now.paints += 1;
            now.subscriptions = tracker.map_or(0, |t| t.sources());
            s.set(now);
        });
    }

    /// Whether the last paint drew or measured [sensitive](TextStyle::sensitive) text.
    pub fn shows_secret(&self) -> bool {
        self.texts.hold_secret()
    }

    /// Drops the kept layouts and wipes the secrets among them.
    pub fn clear_texts(&mut self) {
        self.texts.clear();
    }
}

/// The layouts a canvas keeps between paints, one slot per text call in call order.
#[derive(Default)]
pub(crate) struct Texts {
    /// The [`TextTurn`] stays with the slot when its text changes.
    slots: Vec<(Slot, TextTurn)>,
    /// The next call's slot.
    next: usize,
    warned: bool,
}

enum Slot {
    Empty,
    Own(KeptText),
    /// The layout is in this earlier slot.
    Same(usize),
}

struct KeptText {
    text: String,
    /// As given, before `adjust`.
    style: TextStyle,
    adjust: TextAdjust,
    layout: TextLayout,
}

impl KeptText {
    fn is(&self, text: &str, style: &TextStyle, adjust: TextAdjust) -> bool {
        self.text == text && self.style == *style && self.adjust == adjust
    }
}

impl Drop for KeptText {
    fn drop(&mut self) {
        if self.style.sensitive {
            wipe(&mut self.text);
        }
    }
}

fn capped(text: &str) -> &str {
    // A `char` has at least one byte.
    if text.len() <= MAX_PAINTER_TEXT_CHARS {
        return text;
    }
    text.char_indices()
        .nth(MAX_PAINTER_TEXT_CHARS)
        .map_or(text, |(end, _)| &text[..end])
}

impl Texts {
    fn begin(&mut self) {
        self.next = 0;
    }

    /// The slot of the next text call. `None` past [`MAX_PAINTER_TEXTS`].
    fn take_slot(&mut self) -> Option<usize> {
        let i = self.next;
        if i >= MAX_PAINTER_TEXTS {
            if !self.warned {
                self.warned = true;
                warn(TEXTS_CUT, 1);
            }
            return None;
        }
        self.next += 1;
        if i == self.slots.len() {
            self.slots.push((Slot::Empty, TextTurn::default()));
        }
        Some(i)
    }

    /// The layout for the call in `slot`: kept, shared or new. `None` when there is nothing to lay
    /// out, which leaves the slot as it is.
    fn layout(
        &mut self,
        slot: usize,
        painter: &mut TextPainter,
        text: &str,
        style: &TextStyle,
        adjust: TextAdjust,
    ) -> Option<&TextLayout> {
        let text = capped(text);
        if text.is_empty() || !style.size.is_finite() || style.size <= 0.0 {
            return None;
        }
        let own = |s: &(Slot, TextTurn)| match &s.0 {
            Slot::Own(k) => k.is(text, style, adjust),
            _ => false,
        };
        let found = match self.slots[slot].0 {
            Slot::Own(ref k) if k.is(text, style, adjust) => Some(slot),
            Slot::Same(j) if j < slot && own(&self.slots[j]) => Some(j),
            _ => None,
        };
        let at = match found {
            Some(at) => at,
            None => {
                let earlier = slot.saturating_sub(TEXT_LOOK_BACK)..slot;
                if let Some(j) = earlier.rev().find(|&j| own(&self.slots[j])) {
                    self.slots[slot].0 = Slot::Same(j);
                    j
                } else {
                    let laid = adjust
                        .apply(style)
                        .with_max_lines(Some(1))
                        .with_editable(false);
                    self.slots[slot].0 = Slot::Own(KeptText {
                        text: text.to_owned(),
                        style: *style,
                        adjust,
                        layout: painter.layout(text, &laid, None),
                    });
                    #[cfg(test)]
                    STATS.with(|s| {
                        let mut now = s.get();
                        now.text_layouts += 1;
                        s.set(now);
                    });
                    slot
                }
            }
        };
        match &self.slots[at].0 {
            Slot::Own(k) => Some(&k.layout),
            _ => None,
        }
    }

    /// A shared layout needs no check, because its owner is in the list too.
    fn hold_secret(&self) -> bool {
        self.slots
            .iter()
            .any(|(slot, _)| matches!(slot, Slot::Own(kept) if kept.style.sensitive))
    }

    /// Drops the slots that this paint did not use.
    fn finish(&mut self) {
        self.slots.truncate(self.next);
    }

    fn clear(&mut self) {
        self.slots.clear();
    }
}

/// Work done by this thread's canvases, for the tests of a steady canvas.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Stats {
    pub paints: usize,
    pub text_layouts: usize,
    /// Sources the last painted canvas is subscribed to.
    pub subscriptions: usize,
}

#[cfg(test)]
thread_local! {
    static STATS: std::cell::Cell<Stats> = const {
        std::cell::Cell::new(Stats {
            paints: 0,
            text_layouts: 0,
            subscriptions: 0,
        })
    };
}

#[cfg(test)]
pub(crate) fn stats() -> Stats {
    STATS.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests;
