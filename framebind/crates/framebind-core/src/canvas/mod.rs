//! Custom drawing: the canvas element ([`BuildCx::canvas`](crate::BuildCx::canvas)) and the
//! [`Painter`] its paint callback draws with.
//!
//! A canvas is an element whose content is drawn by a callback instead of a background or a
//! text: a chart, a meter, a spinner. The callback runs inside the paint walk each time the
//! element is painted, with a painter that maps its shapes onto the scene's primitives
//! (rounded rects, strokes, lines, shadows, glyphs, icons, pictures and clips).
//!
//! # Reactivity
//!
//! The callback is tracked like a binding: every signal or memo it reads is noted, and a later
//! change to one of them asks for a repaint (never a relayout, a rebuild or an accessibility
//! update). Because it must draw into the scene, it cannot run in the flush as an effect does:
//! a [`Tracker`] (an effect whose reads are collected outside its runs) holds the reads made
//! during the paint, and its own run only marks the tree for a repaint, whose walk runs the
//! callback again and collects exactly the reads it makes this time (reads of the last paint
//! that this one did not make are dropped). A canvas that reads nothing is painted with the
//! frames that paint anyway, and nothing else makes it run.
//!
//! A canvas that is not painted (outside its clip, or with an empty or fully faded box) keeps
//! the reads of its last paint. The first change to one of them asks for one frame, whose
//! walk skips the canvas again, and drops them all (the tracker's run forgets its reads, as an
//! effect run does): later changes ask for nothing until the canvas is painted again, and
//! that paint collects its reads afresh.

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

/// The most points [`Painter::polyline`] draws; the points after them are ignored.
pub const MAX_POLYLINE_POINTS: usize = 4096;

/// The most `char`s [`Painter::text`] draws and [`Painter::measure_text`] measures of one text;
/// the rest are ignored (cut on a `char` boundary).
pub const MAX_PAINTER_TEXT_CHARS: usize = 4096;

/// The most [`Painter::text`] and [`Painter::measure_text`] calls one paint of a canvas keeps a
/// layout for. Later calls in the same paint draw nothing and measure `(0.0, 0.0)`, and the
/// canvas raises one `CanvasTextsCut` [warning](crate::App::take_warnings), once in its life.
pub const MAX_PAINTER_TEXTS: usize = 256;

/// The warning raised once by a canvas whose paint makes more than [`MAX_PAINTER_TEXTS`] text
/// calls.
const TEXTS_CUT: &str = "CanvasTextsCut";

/// The most [`Painter::image`] calls one paint of a canvas draws. Later calls in the same
/// paint draw nothing, and the canvas raises one `CanvasImagesCut`
/// [warning](crate::App::take_warnings), once in its life.
pub const MAX_PAINTER_IMAGES: usize = 64;

/// The warning raised once by a canvas whose paint makes more than [`MAX_PAINTER_IMAGES`]
/// image calls.
const IMAGES_CUT: &str = "CanvasImagesCut";

/// How many earlier text calls of the same paint a [`Painter::text`] or
/// [`Painter::measure_text`] call looks back through for the same text and style, to share its
/// layout (a label measured, then drawn).
const TEXT_LOOK_BACK: usize = 8;

const TRANSPARENT: Rgba = Rgba(0, 0, 0, 0);

/// What the debug check calls the code that may only read signals.
const PAINT_CALLBACK: &str = "a canvas's paint callback (it runs inside the paint walk)";

/// An axis-aligned rectangle in dp for the [`Painter`], in the canvas's own coordinates:
/// `(x, y)` is its top-left corner, from the canvas box's top-left, and `w` × `h` its size.
///
/// Build one with [`PaintRect::new`] (or from a [`LayoutFrame`](crate::LayoutFrame)).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct PaintRect {
    /// Left edge, in dp from the canvas's left.
    pub x: f32,
    /// Top edge, in dp from the canvas's top.
    pub y: f32,
    /// Width in dp.
    pub w: f32,
    /// Height in dp.
    pub h: f32,
}

impl PaintRect {
    /// The rectangle at `(x, y)`, `w` wide and `h` tall, in dp.
    #[must_use]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> PaintRect {
        PaintRect { x, y, w, h }
    }
}

/// A layout frame as a paint rectangle: the same `x`, `y`, `w` and `h`, unchanged. A canvas
/// keeps no children, so a frame drawn in one is another element's, in that element's parent's
/// coordinates: move it by where the canvas's box sits in the same coordinates first, or it is
/// drawn off by that much.
impl From<LayoutFrame> for PaintRect {
    fn from(f: LayoutFrame) -> PaintRect {
        PaintRect::new(f.x, f.y, f.w, f.h)
    }
}

/// Draws into a canvas element's box (see [`BuildCx::canvas`](crate::BuildCx::canvas)).
///
/// Coordinates and sizes are dp, with (0, 0) at the box's top-left corner (its border box:
/// padding does not move it). The painter converts to physical px, applies the opacity and
/// the paint transform the element is drawn with (its own [`Visual::opacity`] and its
/// ancestors' opacities and [transforms](crate::BuildCx::bind_transform)), and clips to the
/// box: nothing drawn shows outside it. Under an ancestor's scale the painter maps dp with the
/// scaled factor, so shapes land where the box is drawn; its text is laid out and its icons
/// are made at the scaled size. Later calls draw over earlier ones.
///
/// Colours are final: resolve theme roles inside the paint callback (reading
/// [`Env::dark`](crate::Env::dark) there), so a theme switch repaints the canvas.
///
/// Every method drops geometry it cannot draw instead of panicking: a coordinate, size, radius
/// or width that is not finite, a negative size, radius or blur, a width of 0 or less. A shape
/// whose colour ends up with an alpha of 0 draws nothing. Finite values are held to
/// ±[`MAX_DP`](crate::MAX_DP) dp, as element styles are, and so are the positions they make
/// with the box's own: what reaches the scene is finite and within ±`MAX_DP` × the scale. A
/// steady canvas draws each frame without touching the heap: a text is laid out once and kept
/// until it, its style or the user's text settings change, and a picture's cache entry is made
/// at its first draw and kept while it is drawn. Those first steps, and a picture's arrival,
/// are events that may allocate; a frame that repeats the last paint allocates nothing.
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
    /// The app's image cache, which [`Painter::image`] asks through no signal, and the warnings
    /// its draws count.
    images: &'a mut ImageCache,
    warnings: &'a Warnings,
    /// This paint's [`Painter::image`] calls so far, against [`MAX_PAINTER_IMAGES`]: a count
    /// of this paint only, so the painter holds it.
    pictures: u8,
    /// Whether the canvas has raised its [`IMAGES_CUT`] warning (kept for its life).
    pictures_warned: &'a mut bool,
    adjust: TextAdjust,
    /// The box's top-left in dp as `scale` maps it: where the box is drawn, divided by the zoom
    /// of the transforms above it (1 without one), so that `(origin + local) * scale` is
    /// where a local point is drawn.
    origin: (f32, f32),
    /// The box's size in dp.
    size: (f32, f32),
    /// Physical px per dp of the box's own lengths: the viewport's, times the zoom of the
    /// transforms above the box.
    scale: f32,
    /// Multiplied into every colour's alpha, in 0..=1.
    opacity: f32,
    /// The canvas, or a box it lies in, is marked as a secret, and so is each picture drawn on it.
    secret: bool,
    /// Sensitive text is laid out and not drawn, so no letter of it is rasterised
    /// ([`Env::secrets_hidden`](crate::Env::secrets_hidden)). The caller takes the rest back.
    hide_secrets: bool,
}

/// Shows the box and the scale only: never what is drawn.
impl std::fmt::Debug for Painter<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Painter")
            .field("size", &self.size)
            .field("scale", &self.scale)
            .finish_non_exhaustive()
    }
}

impl Painter<'_> {
    /// The box's size in dp, `(width, height)`: the area that shows.
    #[must_use]
    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    /// Fills `rect` with `color`, its corners rounded by `radii` (top-left, top-right,
    /// bottom-right, bottom-left, in dp).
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

    /// Strokes the outline of `rect` with a line `width` dp wide, drawn inside the rectangle
    /// (as an element's border is), its corners rounded by `radii`. The inside is not filled.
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

    /// A straight line from `from` to `to`, `width` dp wide, with round caps: every point
    /// within `width / 2` of the segment. A line of zero length is a dot `width` across.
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

    /// Lines joining `points` in order, each as [`Painter::line`] draws it, so the joins are
    /// round. At most [`MAX_POLYLINE_POINTS`] points are drawn; the rest are ignored. Fewer
    /// than two draw nothing, and a segment with an end that is not finite is left out. With a
    /// translucent colour the joins, drawn twice, show darker.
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

    /// A drop shadow of `rect`, moved down by `style.dy` and blurred by `style.blur` (dp), as
    /// an element's [`Visual::shadow`](crate::Visual::shadow). `radius` is the corner radius
    /// of the shadow's shape in dp, the same at every corner. Nothing is drawn when `rect` is
    /// not finite or has a negative size, `radius` is not finite or is negative, `style.dy` or
    /// `style.blur` is not finite, `style.blur` is negative, or the colour (faded by the
    /// canvas's opacity) is fully transparent. Shadows draw under the shapes drawn before them
    /// only where they do not overlap; draw the shadow first.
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

    /// Draws `text` on one line with the top-left corner of its line box at `at`. There is no
    /// wrapping, and a line break cuts the text there with an ellipsis. `style.size` is in dp
    /// and the text follows the user's text settings as text elements do: it is laid out at
    /// dp × the scale × [`Env::font_scale`](crate::Env::font_scale), at its weight plus the
    /// bold-text adjustment. A [`TextStyle::sensitive`] text is never cached by the text
    /// painter, and the canvas's own copy of it is wiped when it is replaced or dropped. At
    /// most [`MAX_PAINTER_TEXT_CHARS`] `char`s are drawn; the rest are ignored.
    ///
    /// Each call keeps its layout in the canvas, by call order, even while it draws nothing
    /// (a label faded to alpha 0, a position that is not finite): a steady canvas lays nothing
    /// out. A call with the same text and style as one of the few calls just before it in the
    /// same paint (see [`Painter::measure_text`]) shares that call's layout. At most
    /// [`MAX_PAINTER_TEXTS`] `text` and `measure_text` calls of one paint keep a layout; a
    /// later call draws nothing (and the canvas warns once).
    pub fn text(&mut self, text: &str, at: (f32, f32), style: &TextStyle, color: Rgba) {
        // The slot first, so whether this call shows does not move the later calls' slots.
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

    /// The size [`Painter::text`] draws `text` at with `style`, `(width, line height)` in dp,
    /// so a label can be centred or right-aligned: draw it at `x - width` to end at `x`, or at
    /// `x - width / 2.0` to centre it on `x`. One line, laid out as `text` lays it out (the
    /// user's font scale and bold-text setting included, a line break cut with an ellipsis).
    ///
    /// It shares `text`'s cache, one kept layout per call in call order: a steady canvas
    /// measures without laying anything out again. A text measured and then drawn with the
    /// same style shares one layout, when the drawing call comes at most 8 text calls after
    /// the measuring one (measure two labels, then draw both, say). At most
    /// [`MAX_PAINTER_TEXT_CHARS`] `char`s are measured. An empty text or a size that is not
    /// finite and positive measures `(0.0, 0.0)`, and so does a call past the first
    /// [`MAX_PAINTER_TEXTS`] `text` and `measure_text` calls of one paint (the canvas warns
    /// once).
    pub fn measure_text(&mut self, text: &str, style: &TextStyle) -> (f32, f32) {
        let Some(slot) = self.texts.take_slot() else {
            return (0.0, 0.0);
        };
        match self.texts.layout(slot, self.text, text, style, self.adjust) {
            Some(layout) => (layout.width / self.scale, layout.line_px / self.scale),
            None => (0.0, 0.0),
        }
    }

    /// Draws `icon` tinted with `color`, as large as `rect`'s shorter side and centred in it,
    /// as an [icon element](crate::BuildCx::icon) draws it: the outline is rasterised once per
    /// icon and pixel size into the glyph atlas, and drawn from there after that. An icon that
    /// cannot be drawn (too big for the atlas, or malformed path data) draws nothing and raises
    /// one [warning](crate::App::take_warnings).
    pub fn icon(&mut self, icon: IconData, rect: PaintRect, color: Rgba) {
        let (Some(bounds), Some(color)) = (self.rect(rect), self.color(color)) else {
            return;
        };
        crate::icon::draw(self.scene, self.text, &icon, bounds, 1.0, color);
    }

    /// Draws `image` fitted into `rect` by `fit`, its corners rounded by `radii` (in dp), as an
    /// [image element](crate::BuildCx::image) draws it: through the app's image cache, which
    /// decodes it off the UI thread at about `rect`'s size in px the first time it is drawn.
    /// Until its picture is on the GPU, and when it fails, it draws nothing; the canvas is
    /// painted again when the picture arrives. A `rect` with no area, or that cannot be drawn,
    /// draws nothing and asks the cache for nothing. A canvas faded to opacity 0 does not run
    /// its paint callback, so its pictures are not asked for, nor decoded, until it fades in
    /// (an image element asks even while it is faded out).
    ///
    /// Glass over it shows it, blurred; mark the canvas of a secret one with
    /// [`mark_secret`](crate::BuildCx::mark_secret).
    ///
    /// At most [`MAX_PAINTER_IMAGES`] `image` calls of one paint draw; a later call draws
    /// nothing (and the canvas warns once). The call reads no signal and sets none: a canvas
    /// whose pictures are all shown asks for no frame.
    pub fn image(&mut self, image: &Image, rect: PaintRect, radii: [f32; 4], fit: ImageFit) {
        // Counted first, so whether this call shows does not move the bound.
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

    /// Counts one [`Painter::image`] call: false past [`MAX_PAINTER_IMAGES`] in this paint
    /// (warned once per canvas).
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

    /// Runs `f` with what it draws clipped to `rect` (and still to the box). Coordinates
    /// inside stay the canvas's. A `rect` that cannot be drawn shows nothing, so `f` is not
    /// run.
    pub fn with_clip(&mut self, rect: PaintRect, f: impl FnOnce(&mut Painter<'_>)) {
        let Some(clip) = self.rect(rect) else {
            return;
        };
        self.scene.push_clip(clip);
        f(self);
        self.scene.pop_clip();
    }

    /// `r` in physical px, absolute; `None` when not finite or of negative size.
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

    /// `(x, y)` in physical px, absolute; `None` when not finite.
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

    /// Corner radii in physical px; `None` when one is not finite or negative.
    fn radii(&self, radii: [f32; 4]) -> Option<[f32; 4]> {
        radii
            .iter()
            .all(|r| r.is_finite() && *r >= 0.0)
            .then(|| radii.map(|r| length(r) * self.scale))
    }

    /// One corner radius in physical px; `None` when not finite or negative.
    fn radius(&self, radius: f32) -> Option<f32> {
        (radius.is_finite() && radius >= 0.0).then(|| length(radius) * self.scale)
    }

    /// A stroke width in physical px; `None` when not finite or not positive.
    fn width(&self, width: f32) -> Option<f32> {
        (width.is_finite() && width > 0.0).then(|| length(width) * self.scale)
    }

    /// `c` faded by the opacity; `None` when nothing of it shows.
    fn color(&self, c: Rgba) -> Option<Rgba> {
        let c = fade(c, self.opacity);
        (c.3 > 0).then_some(c)
    }
}

/// The paint callback of a canvas element, a boxed `Fn(&mut Painter)`.
pub(crate) type PaintFn = Box<dyn Fn(&mut Painter<'_>)>;

/// A canvas element's callback and what it needs between paints.
pub(crate) struct Canvas {
    paint: PaintFn,
    /// Holds the reads of the last paint; `None` when the element had no live scope.
    tracker: Option<Tracker>,
    /// The scope the tracker belongs to (inside the element's): it owns what a callback
    /// creates (which debug builds refuse), and makes `reads_below` see the element's scope
    /// as outliving it.
    binding: Option<Scope>,
    /// The element's scope, for the debug check that the callback reads nothing it outlives.
    #[cfg(debug_assertions)]
    scope: Option<Scope>,
    texts: Texts,
    /// Whether this canvas has raised its [`IMAGES_CUT`] warning.
    pictures_warned: bool,
}

/// Where and how a canvas is painted this time.
pub(crate) struct Place {
    /// The box's top-left in dp, divided by the zoom it is drawn at (see `Painter::origin`).
    pub origin: (f32, f32),
    /// The box's size in dp as laid out.
    pub size: (f32, f32),
    /// Physical px per dp, times the zoom.
    pub scale: f32,
    pub opacity: f32,
    pub adjust: TextAdjust,
    /// See `Painter::secret`.
    pub secret: bool,
    /// See `Painter::hide_secrets`.
    pub hide_secrets: bool,
}

impl Canvas {
    /// `scope` is the element's; `tracking` the tracker made for it and the scope that owns it.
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

    /// Runs the callback into `scene`, clipped by the caller to the box, drawing pictures
    /// through `images` and counting its warnings in `warnings`. Must run inside the runtime
    /// (the paint walk is entered in it).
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
                // As for semantics bindings: what the callback reads must live as long as the
                // element, or its next paint reads a disposed signal and panics.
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

    /// Whether the last paint drew or measured text in a
    /// [sensitive](TextStyle::sensitive) style.
    pub fn shows_secret(&self) -> bool {
        self.texts.hold_secret()
    }

    /// Drops the kept text layouts (wiping the copies of secrets): the fonts, the text
    /// settings or the lock path cleared every text cache.
    pub fn clear_texts(&mut self) {
        self.texts.clear();
    }
}

/// The text layouts a canvas keeps between paints, one slot per [`Painter::text`] or
/// [`Painter::measure_text`] call in call order: a call whose text, style and text settings
/// are those of the same call last time reuses its layout, so a steady canvas lays nothing out.
/// A call that matches one of the [`TEXT_LOOK_BACK`] calls before it in the same paint points
/// at that call's layout instead of keeping its own. At most [`MAX_PAINTER_TEXTS`] slots.
#[derive(Default)]
pub(crate) struct Texts {
    /// Each with what became of its text in the last paint, for the text painter: a label whose
    /// text changes keeps that.
    slots: Vec<(Slot, TextTurn)>,
    /// The next call's index in this paint.
    next: usize,
    /// Whether this canvas has raised its [`TEXTS_CUT`] warning.
    warned: bool,
}

enum Slot {
    /// A call that had nothing to lay out.
    Empty,
    Own(KeptText),
    /// The layout of an earlier call of the same paint, by index.
    Same(usize),
}

struct KeptText {
    text: String,
    /// As given, `px` in dp.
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

/// `text` cut to its first [`MAX_PAINTER_TEXT_CHARS`] `char`s.
fn capped(text: &str) -> &str {
    // A text of at most that many bytes has at most that many chars: no walk.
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

    /// This paint's next text call's slot, whether or not it lays anything out; `None` past
    /// [`MAX_PAINTER_TEXTS`] calls in this paint (warned once per canvas).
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

    /// The layout for the call in `slot`: kept, shared with an earlier call, or laid out now.
    /// `None` when there is nothing to lay out (an empty text, a size that is not finite and
    /// positive); the slot then keeps what it had.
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
                // The one replaced drops here (and is wiped if it was a secret).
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

    /// Whether a kept text is a secret's. A slot that shares an earlier call's layout needs no
    /// look: the earlier one is kept too.
    fn hold_secret(&self) -> bool {
        self.slots
            .iter()
            .any(|(slot, _)| matches!(slot, Slot::Own(kept) if kept.style.sensitive))
    }

    /// Drops the layouts of calls this paint did not make.
    fn finish(&mut self) {
        self.slots.truncate(self.next);
    }

    /// Drops every kept layout (wiping the copies of secrets).
    fn clear(&mut self) {
        self.slots.clear();
    }
}

/// What the canvases on this thread did, for the tests that pin a steady canvas to no work
/// that would touch the heap.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Stats {
    /// Paint callbacks run.
    pub paints: usize,
    /// Texts laid out (not reused).
    pub text_layouts: usize,
    /// The sources the last canvas painted is subscribed to.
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
