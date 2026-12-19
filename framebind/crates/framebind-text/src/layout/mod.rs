use framebind_render::backend::{Atlas, TextureUpload};
use framebind_render::color::Rgba;
use framebind_render::geometry::Rect;
use framebind_render::scene::{ColorGlyph, Glyph, Scene};

use std::collections::HashMap;

use crate::atlas::{AtlasEntry, AtlasKey, AtlasUpload, GlyphAtlas, GlyphKey, IconKey};
use crate::fallback::FontCollection;
use crate::font::{ColorFormat, Font};
use crate::icon::{self, IconData, IconIds, IconProblem};
use crate::raster::outline::OutlineScratch;
use crate::raster::{Raster, RasterRequest, RasterScratch, blank_bitmap, rasterise};
use crate::shape::{ShapeConfig, ShapedGlyph, Shaper, shape_text};
use crate::weight;
use crate::wrap::{self, ParaCache, TextLayout, TextStyle};

pub(crate) const SUBPIXEL_BUCKETS: u8 = 4;

/// The side the grey atlas of [`TextPainter::new`] and [`TextPainter::with_collection`] starts
/// at: 1024 px, 1 MiB of 1-byte pixels.
const GREY_ATLAS_INITIAL_PX: u32 = 1024;
/// The side it grows to at most: 2048 px, 4 MiB. A glyph that finds no room first evicts the
/// entries not used in the last two frames, then grows the atlas; one that does not fit at
/// this side is tried again after `GREY_RETRY_FRAMES`.
const MAX_GREY_ATLAS_PX: u32 = 2048;

/// The side the color atlas starts at: 512 px, 1 MiB of RGBA.
const COLOR_ATLAS_INITIAL_PX: u32 = 512;
/// The side it grows to at most: 1024 px, 4 MiB, the same bytes as the grey atlas at its
/// largest (spec §4.3).
pub(crate) const MAX_COLOR_ATLAS_PX: u32 = 1024;

/// How many frames a color glyph that did not fit, or a glyph too big for any atlas, waits
/// before it is tried again (in case stale entries can be evicted by then), unless its atlas
/// repacks or is uploaded again first.
const UNPACKABLE_RETRY_FRAMES: u64 = 60;

/// The same for a grey glyph that did not fit a full grey atlas: the glyphs filling it may go
/// stale as soon as the next frame, and a grey glyph is cheap to rasterise again.
const GREY_RETRY_FRAMES: u64 = 2;

/// At most this many unpackable glyphs are remembered; past it the list starts over.
const UNPACKABLE_MAX: usize = 1024;

/// Whether a color glyph has come out with neither color nor an outline (see
/// [`TextPainter::emoji_without_color`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Colorless {
    No,
    Pending,
    Reported,
}

/// Shapes text and pushes pixel-aligned glyph quads into a [`Scene`]. Ordinary glyphs go to the
/// grey atlas and are tinted with the text color; color glyphs (emoji) go to a color atlas
/// made on the first one, and only the text color's alpha applies to them.
///
/// The GPU needs both atlases: hosts take [`TextPainter::take_uploads`] and call
/// [`TextPainter::reupload_all`] for a new texture. [`TextPainter::atlas_mut`] reaches the grey
/// atlas alone.
pub struct TextPainter {
    fonts: FontCollection,
    /// The shaper's buffer, kept for every plain text the painter shapes.
    shaper: Shaper,
    /// Shaped paragraphs from earlier layouts.
    paras: ParaCache,
    atlas: GlyphAtlas,
    color_atlas: Option<GlyphAtlas>,
    /// [`Font::color_format`] by font id, read on first use (a font id never changes font).
    color_formats: Vec<Option<ColorFormat>>,
    /// The outline path's scratch, kept between glyphs.
    raster: RasterScratch,
    /// Initial and largest side of the color atlas.
    color_atlas_sizes: (u32, u32),
    /// Glyphs and icons that did not fit in their atlas (it was full at its largest size, or
    /// they are too big for it), so are not rasterised again every frame.
    unpackable: HashMap<AtlasKey, Unpackable>,
    colorless: Colorless,
    /// The ids icons are keyed by in the atlas (see `crate::icon`).
    icons: IconIds,
    /// Glyphs rasterised so far.
    #[cfg(test)]
    rasterised: usize,
    /// Icon masks rasterised so far.
    #[cfg(test)]
    icon_rasters: usize,
}

impl TextPainter {
    /// A painter with one font and no fallback, whose atlas starts at 1024 px
    /// (`GREY_ATLAS_INITIAL_PX`) and grows to at most 2048 px (`MAX_GREY_ATLAS_PX`).
    pub fn new(font: Font) -> Self {
        TextPainter::with_atlas(font, GREY_ATLAS_INITIAL_PX, MAX_GREY_ATLAS_PX)
    }

    /// A painter with one font and no fallback, whose square grey atlas starts at `initial` px
    /// and grows to at most `max` px. A `max` of 0 counts as 1, and `initial` is held to
    /// 1..=`max`.
    pub fn with_atlas(font: Font, initial: u32, max: u32) -> Self {
        TextPainter::from_parts(FontCollection::single(font), GlyphAtlas::new(initial, max))
    }

    /// A painter that picks a font per run from `fonts` (see [`FontCollection`]), whose atlas
    /// starts at 1024 px (`GREY_ATLAS_INITIAL_PX`) and grows to at most 2048 px
    /// (`MAX_GREY_ATLAS_PX`).
    pub fn with_collection(fonts: FontCollection) -> Self {
        TextPainter::from_parts(
            fonts,
            GlyphAtlas::new(GREY_ATLAS_INITIAL_PX, MAX_GREY_ATLAS_PX),
        )
    }

    fn from_parts(fonts: FontCollection, atlas: GlyphAtlas) -> Self {
        TextPainter {
            fonts,
            shaper: Shaper::new(),
            paras: ParaCache::default(),
            atlas,
            color_atlas: None,
            color_formats: Vec::new(),
            raster: RasterScratch::default(),
            color_atlas_sizes: (COLOR_ATLAS_INITIAL_PX, MAX_COLOR_ATLAS_PX),
            unpackable: HashMap::new(),
            colorless: Colorless::No,
            icons: IconIds::default(),
            #[cfg(test)]
            rasterised: 0,
            #[cfg(test)]
            icon_rasters: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn fonts(&self) -> &FontCollection {
        &self.fonts
    }

    /// The grey atlas.
    pub fn atlas(&self) -> &GlyphAtlas {
        &self.atlas
    }

    /// The grey atlas. Its [`GlyphAtlas::begin_frame`] also ages the color atlas.
    pub fn atlas_mut(&mut self) -> &mut GlyphAtlas {
        &mut self.atlas
    }

    /// The color atlas, once a color glyph has been drawn.
    pub fn color_atlas(&self) -> Option<&GlyphAtlas> {
        self.color_atlas.as_ref()
    }

    /// True once, the first time this is called after a glyph of a `COLR` font could not be
    /// painted (its paint graph is broken, or the table cannot be read) and had no outline to
    /// draw instead, so the emoji is missing; false otherwise. A glyph that falls back to its
    /// outline draws it in the text color and is not reported. A host calls it after each
    /// frame and logs one warning.
    pub fn emoji_without_color(&mut self) -> bool {
        if self.colorless == Colorless::Pending {
            self.colorless = Colorless::Reported;
            return true;
        }
        false
    }

    /// Changes whenever either atlas moves or drops entries (see [`GlyphAtlas::generation`]):
    /// compare it before and after building a scene, and rebuild once if it changed.
    pub fn atlas_generation(&self) -> u64 {
        let color = self.color_atlas.as_ref().map_or(0, GlyphAtlas::generation);
        self.atlas.generation().wrapping_add(color)
    }

    /// The queued uploads of both atlases, each marked with its texture.
    pub fn take_uploads(&mut self) -> Vec<TextureUpload> {
        let mut out = Vec::new();
        let atlases = [
            (Atlas::Grey, Some(&mut self.atlas)),
            (Atlas::Color, self.color_atlas.as_mut()),
        ];
        for (target, atlas) in atlases {
            let Some(atlas) = atlas else {
                continue;
            };
            out.extend(atlas.take_uploads().into_iter().map(|u| match u {
                AtlasUpload::Resize(side) => TextureUpload::resize(target, side),
                AtlasUpload::Region { x, y, w, h, data } => {
                    TextureUpload::region(target, x, y, w, h, data)
                }
                AtlasUpload::Clear => TextureUpload::clear(target),
            }));
        }
        out
    }

    /// Queues both atlases again in full: each drops the uploads it had queued and queues a
    /// `Resize` and one full `Region` ([`AtlasUpload`]). Call whenever the GPU textures are
    /// recreated.
    pub fn reupload_all(&mut self) {
        // A new texture is a fresh chance for color glyphs that did not fit.
        self.unpackable.clear();
        self.atlas.reupload_all();
        if let Some(color) = &mut self.color_atlas {
            color.reupload_all();
        }
    }

    /// Draws `text` at the regular weight with its baseline-left corner at `origin` (physical
    /// pixels). Glyphs that do not fit in the atlas are skipped.
    pub fn draw(
        &mut self,
        scene: &mut Scene,
        text: &str,
        origin: (f32, f32),
        px: f32,
        color: Rgba,
    ) {
        let config = ShapeConfig::paragraph(px, weight::REGULAR, false);
        let glyphs: Vec<ShapedGlyph> = shape_text(&mut self.fonts, &mut self.shaper, text, config)
            .glyphs
            .into_iter()
            .map(|g| g.glyph)
            .collect();
        self.push_glyphs(scene, &glyphs, origin, (px, weight::REGULAR), None, color);
    }

    /// Draws `icon` tinted with `color`: a square mask as wide as `rect`'s shorter side
    /// (physical pixels), centred in it and placed on whole pixels. The mask's side is that
    /// width rounded, then up to an even number (an animated size makes at most one mask per
    /// 2 px); it is rasterised once per icon and side into the grey atlas, and then drawn from
    /// there as a glyph is (see `crate::icon`). A rect that is not finite, or under half a pixel
    /// wide, draws nothing.
    ///
    /// Returns a problem the first time an icon cannot be drawn: its mask would be larger than
    /// a quarter of the atlas's largest side, or its path data is malformed (or holds more than
    /// 4 096 commands or 64 KiB). The painter remembers it per icon, not per size: later calls
    /// draw nothing and return `None` (a malformed icon is not parsed again, at any size), and
    /// nothing is kept in the atlas for it. The caller reports each problem once.
    pub fn draw_icon(
        &mut self,
        scene: &mut Scene,
        icon: &IconData,
        rect: Rect,
        color: Rgba,
    ) -> Option<IconProblem> {
        self.draw_icon_scaled(scene, icon, rect, 1.0, color)
    }

    /// Draws `icon` into `rect` (physical pixels) as [`TextPainter::draw_icon`] does, with
    /// `rect` the box as drawn under a scale of `scale`: the mask is the one for a box of
    /// `rect`'s shorter side divided by `scale`, so it is the same mask for every step of an
    /// animated scale, and its quad is that mask drawn `scale` times as large, centred in
    /// `rect` and not snapped to whole pixels (its atlas rectangle is unchanged, so it is
    /// sampled as a scaled picture). A `scale` of exactly 1 is `draw_icon`, byte for byte, so the
    /// quad is placed on whole pixels there and an icon whose scale reaches 1 may move by under a
    /// pixel at that frame. A `scale` that is not finite or not above 0 draws nothing and
    /// returns `None`.
    pub fn draw_icon_scaled(
        &mut self,
        scene: &mut Scene,
        icon: &IconData,
        rect: Rect,
        scale: f32,
        color: Rgba,
    ) -> Option<IconProblem> {
        if !rect.x.is_finite() || !rect.y.is_finite() || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let px = icon::icon_px(unscaled_side(rect.w.min(rect.h), scale))?;
        let id = self.icons.id(icon)?;
        // Refused before any lookup or mask: reported once per icon, whatever the size, and
        // nothing kept in the atlas for it.
        if px > self.atlas.max_size() / 4 {
            return self.icons.report(id, IconProblem::TooBig);
        }
        let key = IconKey {
            icon: id,
            px: u16::try_from(px).unwrap_or(u16::MAX),
        };
        let entry = match self.atlas.get(key) {
            Some(entry) => entry,
            None => {
                // Malformed at one size is malformed at all: never parsed again.
                if self.icons.is_malformed(id) || self.skip_unpackable(key) {
                    return None;
                }
                #[cfg(test)]
                {
                    self.icon_rasters += 1;
                }
                match icon::rasterise(icon, px) {
                    Ok(bmp) => match self.atlas.insert(key, bmp) {
                        Some(entry) => entry,
                        None => {
                            // A full atlas, as for a grey glyph: tried again in a frame or two.
                            self.remember_unpackable(key, false, GREY_RETRY_FRAMES);
                            return None;
                        }
                    },
                    Err(problem) => return self.icons.report(id, problem),
                }
            }
        };
        if entry.uv.w <= 0.0 || entry.uv.h <= 0.0 {
            return None;
        }
        let side = px as f32;
        let bounds = if scale == 1.0 {
            Rect {
                x: (rect.x + (rect.w - side) / 2.0).round(),
                y: (rect.y + (rect.h - side) / 2.0).round(),
                w: entry.uv.w,
                h: entry.uv.h,
            }
        } else {
            let drawn = side * scale;
            Rect {
                x: rect.x + (rect.w - drawn) / 2.0,
                y: rect.y + (rect.h - drawn) / 2.0,
                w: entry.uv.w * scale,
                h: entry.uv.h * scale,
            }
        };
        scene.push_glyph(Glyph {
            bounds,
            uv: entry.uv,
            color,
        });
        None
    }

    /// Glyphs rasterised so far.
    #[cfg(test)]
    pub(crate) fn rasterised(&self) -> usize {
        self.rasterised
    }

    /// Icon masks rasterised so far.
    #[cfg(test)]
    pub(crate) fn icon_rasters(&self) -> usize {
        self.icon_rasters
    }

    fn color_format(&mut self, font_id: u32) -> ColorFormat {
        let Ok(i) = usize::try_from(font_id) else {
            return ColorFormat::Mono;
        };
        if let Some(Some(known)) = self.color_formats.get(i) {
            return *known;
        }
        let Some(font) = self.fonts.font(font_id) else {
            return ColorFormat::Mono;
        };
        let format = font.color_format();
        if self.color_formats.len() <= i {
            self.color_formats.resize(i + 1, None);
        }
        self.color_formats[i] = Some(format);
        format
    }

    /// The generation of the color atlas (`color`) or the grey one.
    fn generation_of(&self, color: bool) -> u64 {
        if color {
            self.color_atlas.as_ref().map_or(0, GlyphAtlas::generation)
        } else {
            self.atlas.generation()
        }
    }

    /// Rasterises (or finds in an atlas) each glyph and pushes its quad.
    /// `origin` is the baseline-left corner of the run; `glyphs` are relative to it, and were
    /// shaped at `(px, weight)`.
    fn push_glyphs(
        &mut self,
        scene: &mut Scene,
        glyphs: &[ShapedGlyph],
        origin: (f32, f32),
        (px, weight): (f32, u16),
        zoom: Option<Zoom>,
        color: Rgba,
    ) {
        let px_q = (px * 4.0).round().clamp(0.0, f32::from(u16::MAX)) as u16;
        // The color atlas ages with the grey one, which the caller advances once a frame.
        let frame = self.atlas.frame();
        if let Some(c) = &mut self.color_atlas {
            c.set_frame(frame);
        }
        for g in glyphs {
            let format = self.color_format(g.font);
            let pen_x = origin.0 + g.x;
            let pen_y = origin.1 + g.y;
            let x0 = pen_x.floor();
            // Bitmaps cannot be shifted by a fraction of a pixel, so color fonts use one
            // bucket and keep one atlas entry per glyph and size.
            let bucket = if format.has_color() {
                0
            } else {
                (((pen_x - x0) * f32::from(SUBPIXEL_BUCKETS)) as u8).min(SUBPIXEL_BUCKETS - 1)
            };
            let key = GlyphKey {
                font_id: g.font,
                glyph: g.id,
                px_q,
                subpx_x: bucket,
                weight,
            };
            let Some((entry, in_color)) = self.entry(key, format, px) else {
                continue;
            };
            if entry.uv.w <= 0.0 || entry.uv.h <= 0.0 {
                continue;
            }
            let bounds = Rect {
                x: x0 + entry.left as f32,
                y: pen_y.floor() - entry.top as f32,
                w: entry.uv.w,
                h: entry.uv.h,
            };
            let bounds = zoom.map_or(bounds, |z| z.apply(bounds));
            if in_color {
                scene.push_color_glyph(ColorGlyph {
                    bounds,
                    uv: entry.uv,
                    opacity: color.3,
                });
            } else {
                scene.push_glyph(Glyph {
                    bounds,
                    uv: entry.uv,
                    color,
                });
            }
        }
    }

    /// The glyph's atlas entry and whether it is in the color atlas, rasterising it on a miss.
    /// `None` when its font is gone or it does not fit.
    fn entry(&mut self, key: GlyphKey, format: ColorFormat, px: f32) -> Option<(AtlasEntry, bool)> {
        if format.has_color()
            && let Some(e) = self.color_atlas.as_mut().and_then(|c| c.get(key))
        {
            return Some((e, true));
        }
        if let Some(e) = self.atlas.get(key) {
            return Some((e, false));
        }
        if self.skip_unpackable(key) {
            return None;
        }
        let raster = match self.rasterise_miss(key, format, px) {
            Miss::Drawn(raster) => raster,
            Miss::Retired => {
                // Its text goes to the next font once the host lays it out again.
                self.fonts.note_retired();
                return None;
            }
            Miss::Nothing => return None,
        };
        match raster {
            Raster::Grey(bmp) => {
                let entry = self.atlas.insert(key, bmp);
                if entry.is_none() {
                    // The atlas is full of glyphs in use now; some go stale within a frame or
                    // two, and a grey glyph is cheap to rasterise again.
                    self.remember_unpackable(key, false, GREY_RETRY_FRAMES);
                }
                entry.map(|e| (e, false))
            }
            Raster::Missing => {
                if self.colorless == Colorless::No {
                    self.colorless = Colorless::Pending;
                }
                self.atlas.insert(key, blank_bitmap()).map(|e| (e, false))
            }
            Raster::TooBig => {
                self.remember_unpackable(key, true, UNPACKABLE_RETRY_FRAMES);
                None
            }
            Raster::OutlineTooBig => {
                self.remember_unpackable(key, false, UNPACKABLE_RETRY_FRAMES);
                None
            }
            Raster::Color(bmp) => {
                let frame = self.atlas.frame();
                let sizes = self.color_atlas_sizes;
                let color = self.color_atlas.get_or_insert_with(|| {
                    let mut c = GlyphAtlas::new_color(sizes.0, sizes.1);
                    c.set_frame(frame);
                    c
                });
                let entry = color.insert(key, bmp);
                if entry.is_none() {
                    self.remember_unpackable(key, true, UNPACKABLE_RETRY_FRAMES);
                }
                entry.map(|e| (e, true))
            }
        }
    }

    /// Rasterises `key` of its loaded font at `px`, its outline's size checked first
    /// ([`Raster::OutlineTooBig`] when it cannot fit the grey atlas, before any bitmap).
    fn rasterise_miss(&mut self, key: GlyphKey, format: ColorFormat, px: f32) -> Miss {
        // A glyph keeps the font it was shaped with: shaping loaded it and loaded fonts stay,
        // unless a panic in a call into its model retires one. A retired primary stays in its
        // slot and draws nothing; it was reported when it retired.
        let Some(font) = self.fonts.font(key.font_id) else {
            return Miss::Nothing;
        };
        if font.is_retired() {
            return Miss::Nothing;
        }
        let gone = |font: &Font| {
            if font.is_retired() {
                Miss::Retired
            } else {
                Miss::Nothing
            }
        };
        // Faces with color glyphs are never emboldened, nor their outlines when color fails.
        // Both are read from the font at the weight, in its panic boundary.
        let color = format != ColorFormat::Mono;
        let max = self.atlas.max_size();
        let outlines = &mut self.raster.outlines;
        let Some((look, too_big)) = font.call_at(key.weight, |model| {
            let look = weight::raster(model, key.weight, px, color);
            // Color fonts too: a color glyph that cannot be painted falls back to its outline.
            let too_big = too_big_for_grey(model, key.glyph, px, look.embolden, max, outlines);
            (look, too_big)
        }) else {
            return gone(font);
        };
        if too_big {
            return Miss::Drawn(Raster::OutlineTooBig);
        }
        #[cfg(test)]
        {
            self.rasterised += 1;
        }
        let request = RasterRequest {
            glyph: key.glyph,
            px,
            bucket: key.subpx_x,
            weight: key.weight,
            format,
            max_grey_px: max,
        };
        match rasterise(font, &mut self.raster, &request, &look) {
            Some(raster) => Miss::Drawn(raster),
            None => gone(font),
        }
    }

    /// Notes a glyph that did not fit in the color atlas (`color`) or the grey one, at its
    /// largest size, so it is not rasterised again for `retry` frames.
    fn remember_unpackable(&mut self, key: impl Into<AtlasKey>, color: bool, retry: u64) {
        if self.unpackable.len() >= UNPACKABLE_MAX {
            self.unpackable.clear();
        }
        let entry = Unpackable {
            frame: self.atlas.frame(),
            retry,
            color,
            generation: self.generation_of(color),
        };
        self.unpackable.insert(key.into(), entry);
    }

    /// Whether `key` did not fit lately, so is not rasterised again yet. A repack of its atlas
    /// (a new generation) is a fresh chance, and so is a while later.
    fn skip_unpackable(&mut self, key: impl Into<AtlasKey>) -> bool {
        let key = key.into();
        let Some(&u) = self.unpackable.get(&key) else {
            return false;
        };
        let fresh =
            u.generation == self.generation_of(u.color) && self.atlas.frame() < u.frame + u.retry;
        if !fresh {
            self.unpackable.remove(&key);
        }
        fresh
    }

    /// Lays `text` out in lines, left to right (no bidirectional reordering). All sizes are
    /// physical pixels. `max_width` of `None` (or NaN or positive infinity) means no
    /// wrapping; a negative one (negative infinity included) counts as 0 (a break at every
    /// opportunity). See [`TextStyle`] for how its fields are clamped; a style whose `px` is
    /// not finite and positive gives an empty layout.
    ///
    /// Shaped paragraphs are cached for the next layout of the same text and style, except
    /// for a [`TextStyle::sensitive`] text; [`TextPainter::clear_text_caches`] wipes the cache.
    /// The glyphs are not rasterised here, but when the layout is drawn.
    pub fn layout(&mut self, text: &str, style: &TextStyle, max_width: Option<f32>) -> TextLayout {
        let frame = self.atlas.frame();
        wrap::layout(
            &mut self.fonts,
            &mut self.shaper,
            &mut self.paras,
            frame,
            text,
            style,
            max_width,
        )
    }

    /// Wipes and drops every shaped paragraph kept from earlier layouts, and frees the table
    /// of text hashes that found them. They hold copies of the text that was laid out (text
    /// without [`TextStyle::sensitive`] set, which is never kept), so the host calls this
    /// under memory pressure (`framebind-core`'s `App::clear_text_caches` calls [`Self::wipe`] for
    /// it), and [`Self::wipe`] calls it on lock, sign-out and a move to the background. It also replaces the shaper's kept buffer,
    /// which holds the last plain text's glyphs: its items are zeroed first, then the buffer is
    /// dropped and its memory goes back to the app's allocator. And it drops the shape plans of every font of the painter's collection,
    /// whose scripts tell what kinds of text were shaped. Layouts the host itself keeps are its
    /// own to drop.
    pub fn clear_text_caches(&mut self) {
        self.paras.forget();
        // The shaper's buffer holds the last plain run's glyphs (ids that the font's `cmap`
        // maps back to the text): its items are zeroed, then a new buffer replaces it, which
        // also gives the memory back.
        self.shaper.wipe();
        self.shaper = Shaper::new();
        self.fonts.clear_shape_plans();
    }

    /// Wipes what the painter keeps of the text it laid out and drew, for an app's lock, sign-out
    /// and move to the background: [`Self::clear_text_caches`] (every shaped paragraph, wiped, and
    /// the shaper's buffer, zeroed and dropped), then [`Self::clear_glyphs`] (both atlases wiped,
    /// with a clear queued for each GPU texture, and the outline rasteriser's lists wiped and its
    /// zeno scratch replaced), then each font's model parsed again, which drops the caches
    /// harfrust keeps in it (the last code points and glyphs it shaped) and the weight instances.
    /// The next frame lays out and rasterises what it draws again, and builds those anew.
    /// Layouts the host itself keeps are its own to drop.
    pub fn wipe(&mut self) {
        self.clear_text_caches();
        self.clear_glyphs();
        self.fonts.renew_models();
    }

    /// Forgets every rasterised glyph and icon and wipes both atlases, which go back to their
    /// initial size, with a clear queued for each GPU texture; the tables keyed by the glyphs
    /// and icons drawn are freed, not cleared: the set of glyphs drawn is a
    /// fingerprint of the text shown (for a CJK note, close to its characters), so it goes
    /// with the paragraphs. The outline rasteriser's kept points, verbs and working memory,
    /// which hold the last glyph's outline, are overwritten and freed; zeno's scratch, which no
    /// call can overwrite, is replaced. The next frame
    /// rasterises what it draws again; the atlas generation changes, so a scene built across
    /// the call is built once more.
    pub fn clear_glyphs(&mut self) {
        self.atlas.clear();
        if let Some(color) = &mut self.color_atlas {
            color.clear();
        }
        // Keys of glyphs that did not fit name glyphs of that text too: a new table, as a
        // cleared one keeps them in its memory.
        drop(std::mem::take(&mut self.unpackable));
        // The atlas holds no icon now, so their ids can start over.
        self.icons.clear();
        // The outline path's lists and working memory hold the last glyph's outline.
        self.raster.outlines.wipe();
    }

    /// How many shaped paragraphs (and runs) [`Self::clear_text_caches`] would drop: a count,
    /// never what they hold, for a host's tests that clearing reaches the painter.
    pub fn cached_paragraphs(&self) -> usize {
        self.paras.len()
    }

    /// The shaper the painter keeps for plain text.
    #[cfg(test)]
    pub(crate) fn kept_shaper(&self) -> &Shaper {
        &self.shaper
    }

    #[cfg(test)]
    pub(crate) fn paras_mut(&mut self) -> &mut ParaCache {
        &mut self.paras
    }

    /// Takes the font reading thread's answers (see [`FontCollection::read_in_background`]).
    /// True when any arrived: text that waited on a font, drawn with the primary font so far,
    /// would now come out differently, so the host lays every text out again (layouts made
    /// before this call are stale). True once, too, after a font retired while it shaped or
    /// while a glyph of it was rasterised (a panic in a call into its model): text laid out with
    /// it lost that font's glyphs, and its characters go to the next font from then on. Every
    /// cached paragraph is dropped in both cases. Call it once a frame, before layout; it is
    /// cheap, and false without that thread or a retirement.
    pub fn poll_fonts(&mut self) -> bool {
        let changed = self.fonts.poll();
        if changed {
            self.paras.clear();
        }
        changed
    }

    /// Whether the font reading thread still owes an answer, or a font retired while it shaped
    /// or was rasterised (a panic in a call into its model): either way a later
    /// [`Self::poll_fonts`] answers true (a host that only draws on demand keeps a frame coming
    /// until then, or waits for the thread's notification).
    pub fn fonts_pending(&self) -> bool {
        self.fonts.is_pending() || self.fonts.has_unseen_retirement()
    }

    /// Draws a [`TextLayout`] with its top-left corner at `origin` (physical
    /// pixels). A non-finite origin draws nothing.
    pub fn draw_layout(
        &mut self,
        scene: &mut Scene,
        layout: &TextLayout,
        origin: (f32, f32),
        color: Rgba,
    ) {
        self.draw_layout_scaled(scene, layout, origin, 1.0, color);
    }

    /// Draws a [`TextLayout`] as [`TextPainter::draw_layout`] does, drawn `scale` times as
    /// large about `origin`: each glyph's quad is where the layout puts it, with its position
    /// relative to `origin` and its size multiplied by `scale`, and its atlas rectangle is
    /// unchanged, so it is sampled as a scaled picture. The glyphs are the ones the layout's
    /// own size makes: nothing is laid out or rasterised again as `scale` and `origin` change
    /// (the sub-pixel position of a glyph comes from the layout, not from `origin`). A `scale`
    /// of exactly 1 is `draw_layout`, byte for byte: the origin's own sub-pixel offsets then pick the
    /// glyph keys, so a glyph whose scale reaches 1 may move by under a pixel at that frame and
    /// make a raster of its own. A non-finite origin, or a `scale` that is
    /// not finite or not above 0, draws nothing.
    pub fn draw_layout_scaled(
        &mut self,
        scene: &mut Scene,
        layout: &TextLayout,
        origin: (f32, f32),
        scale: f32,
        color: Rgba,
    ) {
        if !origin.0.is_finite() || !origin.1.is_finite() || !scale.is_finite() || scale <= 0.0 {
            return;
        }
        let size = (layout.px, layout.weight);
        for line in &layout.lines {
            if scale == 1.0 {
                let baseline_origin = (origin.0, origin.1 + line.baseline);
                self.push_glyphs(scene, &line.glyphs, baseline_origin, size, None, color);
            } else {
                let zoom = Zoom {
                    anchor: origin,
                    scale,
                };
                let baseline_origin = (0.0, line.baseline);
                self.push_glyphs(
                    scene,
                    &line.glyphs,
                    baseline_origin,
                    size,
                    Some(zoom),
                    color,
                );
            }
        }
    }
}

/// The side of the box `drawn` was scaled from, for the icon mask. A caller multiplies the
/// unscaled side by the scale and this divides it back, which is not exact in `f32`; on a side
/// halfway between two mask sizes (52.5 px, which a 20 dp icon at 2.625 px/dp is) one ulp of
/// error would pick the other mask at some steps of an animated scale. The result is snapped to
/// 1/64 px, far above that error and far below any size a mask is chosen by, so the mask is the
/// same at every step. At a scale of exactly 1 the side is `drawn` itself.
fn unscaled_side(drawn: f32, scale: f32) -> f32 {
    if scale == 1.0 {
        return drawn;
    }
    const GRID: f32 = 64.0;
    (drawn / scale * GRID).round() / GRID
}

/// Where a run of glyphs is drawn when it is scaled: its glyphs are placed relative to
/// `(0, 0)` as a layout places them, and each quad is then moved to `anchor + scale * quad`.
#[derive(Clone, Copy)]
struct Zoom {
    anchor: (f32, f32),
    scale: f32,
}

impl Zoom {
    fn apply(self, r: Rect) -> Rect {
        Rect {
            x: self.anchor.0 + self.scale * r.x,
            y: self.anchor.1 + self.scale * r.y,
            w: self.scale * r.w,
            h: self.scale * r.h,
        }
    }
}

/// What an atlas miss gave.
enum Miss {
    /// The glyph's raster.
    Drawn(Raster),
    /// Its font retired while the glyph was read.
    Retired,
    /// Its font is gone or was retired before.
    Nothing,
}

/// A glyph that did not fit: when it was tried, in which atlas, and that atlas's generation
/// then.
#[derive(Clone, Copy)]
struct Unpackable {
    frame: u64,
    /// Frames to wait before trying again.
    retry: u64,
    color: bool,
    generation: u64,
}

/// Whether the outline of `glyph` at `px` in `font` (the font at the weight drawn), emboldened
/// by `embolden`, is too big for a grey atlas of at most `max` px a side, judged from the
/// outline's control box (read-fonts' `ControlBoundsSink`, the box of every point drawn, curves'
/// control points included) before any bitmap is made: a huge glyph would otherwise allocate
/// its whole bitmap only to be refused by the atlas. A glyph without an outline is not too big.
/// `scratch` lends read-fonts its working memory.
fn too_big_for_grey(
    font: &read_fonts::model::Font,
    glyph: u16,
    px: f32,
    embolden: f32,
    max: u32,
    scratch: &mut OutlineScratch,
) -> bool {
    use read_fonts::model::glyph::outline::{ControlBoundsSink, DrawMemory, DrawOptions};
    let gid = read_fonts::types::GlyphId::new(u32::from(glyph));
    let Some(outline) = font.outline_glyphs().get(gid) else {
        return false;
    };
    let mut sink = ControlBoundsSink::new();
    // An outline that needs more memory than the bound is not drawn at all.
    let Some(memory) = scratch.memory(outline.required_memory_size()) else {
        return false;
    };
    let memory = DrawMemory::from(memory);
    let options = DrawOptions::new().with_ppem(Some(px));
    if outline.draw(&options, memory, &mut sink).is_err() {
        return false;
    }
    let Some(b) = sink.bounding_box() else {
        return false;
    };
    // One pixel of antialiasing and one of the sub-pixel shift on top of the box, and what
    // emboldening adds (each edge moves by the strength).
    let grow = 2.0 + 2.0 * embolden;
    let w = b.x_max - b.x_min + grow;
    let h = b.y_max - b.y_min + grow;
    !(w < max as f32 && h < max as f32)
}

#[cfg(test)]
mod tests;
