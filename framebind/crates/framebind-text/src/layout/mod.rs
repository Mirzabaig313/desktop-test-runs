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
use crate::raster::work::{ColorWork, Work};
use crate::raster::{Raster, RasterRequest, RasterScratch, blank_bitmap, rasterise};
use crate::shape::{ShapeConfig, ShapedGlyph, Shaper, shape_text};
use crate::weight;
use crate::wrap::{self, ParaCache, TextLayout, TextStyle};

mod clip;
mod first_draws;
mod room;

use clip::{Pens, ShownPart};
use first_draws::FrameWork;
pub use first_draws::{FirstDraws, TextTurn};
use room::{Room, Unpackable};

pub(crate) const SUBPIXEL_BUCKETS: u8 = 4;

/// The side the grey atlas of [`TextPainter::new`] and [`TextPainter::with_collection`] starts
/// at: 1024 px, 1 MiB of 1-byte pixels.
const GREY_ATLAS_INITIAL_PX: u32 = 1024;
/// The side it grows to at most: 2048 px, 4 MiB. A glyph that finds no room first evicts the
/// entries not used in the last two frames, then grows the atlas; one that does not fit at
/// this side is tried again after `GREY_RETRY_FRAMES`.
pub(crate) const MAX_GREY_ATLAS_PX: u32 = 2048;

/// The side the color atlas starts at: 512 px, 1 MiB of RGBA.
const COLOR_ATLAS_INITIAL_PX: u32 = 512;
/// The side it grows to at most: 1024 px, 4 MiB, the same bytes as the grey atlas at its
/// largest (spec §4.3).
pub(crate) const MAX_COLOR_ATLAS_PX: u32 = 1024;

/// What a new glyph costs besides its pixels and its outline, in the units of
/// [`crate::raster::work`]: the calls into its font, its bitmap, its entry and its upload.
const NEW_GLYPH_WORK: u64 = 500;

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
    /// How long that list may get before the old ones are looked for.
    unpackable_bound: usize,
    /// The generation of the grey atlas when it last lost more than a sixteenth of its entries at
    /// once: a letter drawn from another sub-pixel position tries for its own once after that.
    places_since: u64,
    colorless: Colorless,
    /// The ids icons are keyed by in the atlas (see `crate::icon`).
    icons: IconIds,
    /// What the frame has spent on new glyphs, and whether lines wait for the next.
    frame_work: FrameWork,
    /// Glyphs rasterised so far.
    #[cfg(test)]
    rasterised: usize,
    /// Icon masks rasterised so far.
    #[cfg(test)]
    icon_rasters: usize,
    /// Draws the lines outside the clip too, as a reference for the skip.
    #[cfg(test)]
    draw_every_line: bool,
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
            unpackable_bound: room::UNPACKABLE_KEPT,
            places_since: 0,
            colorless: Colorless::No,
            icons: IconIds::default(),
            frame_work: FrameWork::default(),
            #[cfg(test)]
            rasterised: 0,
            #[cfg(test)]
            icon_rasters: 0,
            #[cfg(test)]
            draw_every_line: false,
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

    /// Starts a frame, before anything is drawn for it: the glyphs of the frames before age, as
    /// with [`GlyphAtlas::begin_frame`], and new ones are drawn as far as `draws` says.
    ///
    /// With [`FirstDraws::Frame`] or [`FirstDraws::Window`] a frame draws new glyphs until the
    /// work counted for them reaches its budget, which the last one started may pass. A line that
    /// needs a glyph after that is left out of the scene, whole, and
    /// [`owes_glyphs`](Self::owes_glyphs) says so: draw the same text in the next frame and it
    /// comes. The lines come in the order they are drawn, but for the texts that
    /// [`draw_text_layout`](Self::draw_text_layout) lets go first. The layout, its size and its
    /// caret positions do not wait. The work is counted and not timed, so the same frames give the
    /// same scenes on every device. A scene built again in the same frame, as after a change of
    /// [`atlas_generation`](Self::atlas_generation), goes on with what is left. Icons count and
    /// never wait, so many new ones can leave a frame no budget for a glyph. A painter that is
    /// never told draws all.
    pub fn begin_frame(&mut self, draws: FirstDraws) {
        self.atlas.begin_frame();
        if let Some(color) = &mut self.color_atlas {
            color.set_frame(self.atlas.frame());
        }
        let mut lacked = [false, true].map(|color| self.frame_work.lacks_room(color));
        let has_much_stale = self.atlas.has_much_stale();
        lacked[0] |= self.frame_work.lacks_place() && has_much_stale;
        self.frame_work.begin(draws);
        let atlases = [Some(&mut self.atlas), self.color_atlas.as_mut()];
        for (atlas, lacked) in atlases.into_iter().zip(lacked) {
            let Some(atlas) = atlas else { continue };
            atlas.set_packs_first(self.frame_work.is_bounded());
            if lacked && self.frame_work.is_bounded() {
                atlas.make_room();
                self.frame_work.spend(atlas.take_work());
            }
        }
        if lacked[0] && has_much_stale {
            self.places_since = self.atlas.generation();
        }
    }

    /// Whether another frame can draw something that the one since
    /// [`begin_frame`](Self::begin_frame) left out: a line that waits, a letter drawn from another
    /// position, or one the atlas had no room for while it holds glyphs that this frame did not
    /// use, whose room is free two frames later. Draw the same frame again until it is false:
    /// every glyph is then drawn but those that no frame can draw, as the atlas is full of
    /// glyphs in use, or their font has retired. Always false after [`FirstDraws::All`].
    pub fn owes_glyphs(&self) -> bool {
        self.frame_work.owes()
            || (self.frame_work.lacks_place() && self.atlas.has_much_unused())
            || (self.frame_work.lacks_room(false) && self.atlas.may_make_room_later())
            || (self.frame_work.lacks_room(true)
                && self
                    .color_atlas
                    .as_ref()
                    .is_some_and(GlyphAtlas::may_make_room_later))
    }

    /// The grey atlas. Its [`GlyphAtlas::begin_frame`] also ages the color atlas, and renews no
    /// budget for new glyphs, as [`TextPainter::begin_frame`] does.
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
        let run = Run {
            px,
            weight: weight::REGULAR,
            zoom: None,
            color,
            is_field: false,
            goes_first: false,
        };
        self.push_glyphs(scene, &glyphs, origin, run, None);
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
                if self.icons.is_malformed(id) {
                    return None;
                }
                if let Room::NoneSince(_) = self.room_for(key) {
                    self.frame_work.lack_room(false);
                    return None;
                }
                #[cfg(test)]
                {
                    self.icon_rasters += 1;
                }
                let work = Work::unbounded();
                let mask = icon::rasterise(icon, px, self.raster.outlines.grid(), &work);
                self.frame_work.spend(work.spent() + NEW_GLYPH_WORK);
                let inserted = mask.map(|bmp| self.atlas.insert(key, bmp));
                self.frame_work.spend(self.atlas.take_work());
                match inserted {
                    Ok(entry) => match entry {
                        Some(entry) => entry,
                        None => {
                            // A full atlas, as for a grey glyph: tried again in a frame or two.
                            self.remember_unpackable(key, Unpackable::small(false));
                            self.frame_work.lack_room(false);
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

    /// Rasterises (or finds in an atlas) each glyph and pushes its quad, or no quad of the line
    /// when a glyph waits for a later frame, unless `run.is_field`. True when one waits.
    /// `origin` is the baseline-left corner of the line; `glyphs` are relative to it, and were
    /// shaped at the size and weight of `run`. A glyph whose pen is outside `pens` is passed over.
    fn push_glyphs(
        &mut self,
        scene: &mut Scene,
        glyphs: &[ShapedGlyph],
        origin: (f32, f32),
        run: Run,
        pens: Option<Pens>,
    ) -> bool {
        let px_q = (run.px * 4.0).round().clamp(0.0, f32::from(u16::MAX)) as u16;
        // The color atlas ages with the grey one, which the caller advances once a frame.
        let frame = self.atlas.frame();
        if let Some(c) = &mut self.color_atlas {
            c.set_frame(frame);
        }
        let start = self.frame_work.is_bounded().then(|| scene.mark());
        let mut waits = false;
        for g in glyphs {
            let pen_x = origin.0 + g.x;
            let pen_y = origin.1 + g.y;
            if pens.is_some_and(|pens| pens.leaves_out(pen_x, pen_y)) {
                continue;
            }
            let format = self.color_format(g.font);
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
                weight: run.weight,
            };
            // The glyphs of a line that is left out are looked up all the same: those in the
            // atlas count as used, so they are there when the line comes.
            let (entry, in_color) = match self.entry(key, format, run.px, run.goes_first) {
                Found::Entry(entry, in_color) => (entry, in_color),
                Found::Nothing => continue,
                Found::Waits => {
                    waits = true;
                    continue;
                }
            };
            let is_left_out = waits && !run.is_field;
            if is_left_out || entry.uv.w <= 0.0 || entry.uv.h <= 0.0 {
                continue;
            }
            let bounds = Rect {
                x: x0 + entry.left as f32,
                y: pen_y.floor() - entry.top as f32,
                w: entry.uv.w,
                h: entry.uv.h,
            };
            push_quad(scene, entry.uv, bounds, in_color, &run);
        }
        if waits {
            self.frame_work.owe_line();
        }
        if waits
            && !run.is_field
            && let Some(start) = start
        {
            scene.rewind(start);
        }
        waits
    }

    /// The glyph's atlas entry, rasterising it on a miss while the budget lasts, which is larger for
    /// a text that `goes_first`.
    fn entry(&mut self, key: GlyphKey, format: ColorFormat, px: f32, goes_first: bool) -> Found {
        if format.has_color()
            && let Some(e) = self.color_atlas.as_mut().and_then(|c| c.get(key))
        {
            return Found::Entry(e, true);
        }
        if let Some(e) = self.atlas.get(key) {
            return Found::Entry(e, false);
        }
        let room = self.room_for(key);
        if let Room::NoneSince(refused) = room {
            return self.without_room(key, refused);
        }
        // For its own position, when a little room has come: that is for letters that are missing,
        // or a page would come to its own positions one by one, packing the atlas for each.
        if let Room::MayHaveCome(refused) = room
            && self.frame_work.is_bounded()
            && !refused.is_before(self.places_since)
            && let Some(entry) = self.other_bucket(key)
        {
            self.frame_work.lack_place();
            return Found::Entry(entry, false);
        }
        let is_spent = self.frame_work.is_spent(goes_first);
        // While lines wait, a letter that has a stand-in leaves them the budget.
        if (is_spent || self.frame_work.owed_lines())
            && let Some(entry) = self.other_bucket(key)
        {
            self.frame_work.owe_letter();
            return Found::Entry(entry, false);
        }
        // Its line was drawn without it, as there was no room: it does not vanish for the retry.
        let is_missed = matches!(room, Room::MayHaveCome(refused) if !refused.holds_line);
        if is_spent {
            let font = self.fonts.font(key.font_id);
            if font.is_none_or(Font::is_retired) {
                return Found::Nothing;
            }
            if is_missed {
                self.frame_work.owe_letter();
                return Found::Nothing;
            }
            return Found::Waits;
        }
        if let Some((entry, in_color)) = self.draw_new(key, format, px, goes_first) {
            return Found::Entry(entry, in_color);
        }
        let Some(&(mut refused)) = self.unpackable.get(&AtlasKey::Glyph(key)) else {
            return Found::Nothing;
        };
        // Glyphs that this frame has not used are of a page that went, or are drawn further down:
        // the next frame knows, and the line waits for it.
        let atlas = self.atlas_of(refused.color);
        refused.holds_line = !is_missed
            && self.frame_work.is_bounded()
            && atlas.is_some_and(GlyphAtlas::may_make_room_later);
        self.without_room(key, refused)
    }

    /// What is drawn of a glyph that found no room, as `refused` says, when none has come since.
    fn without_room(&mut self, key: GlyphKey, mut refused: Unpackable) -> Found {
        if refused.is_too_big {
            return Found::Nothing;
        }
        if !self.frame_work.is_bounded() {
            self.frame_work.lack_room(refused.color);
            return Found::Nothing;
        }
        // In use like any other: packing the atlas again never takes a letter off the screen.
        if let Some(entry) = self.other_bucket(key) {
            self.frame_work.lack_place();
            return Found::Entry(entry, false);
        }
        self.frame_work.lack_room(refused.color);
        // In a later frame every glyph that fills the atlas is known to be in use.
        refused.holds_line &= refused.frame == self.atlas.frame();
        self.unpackable.insert(AtlasKey::Glyph(key), refused);
        if refused.holds_line {
            Found::Waits
        } else {
            Found::Nothing
        }
    }

    /// Rasterises the glyph of `key` and puts it in its atlas, and charges the frame for it. The
    /// entry and whether it is in the color atlas, or `None` when it cannot be drawn.
    fn draw_new(
        &mut self,
        key: GlyphKey,
        format: ColorFormat,
        px: f32,
        goes_first: bool,
    ) -> Option<(AtlasEntry, bool)> {
        self.unpackable.remove(&AtlasKey::Glyph(key));
        self.frame_work.start_glyph(goes_first);
        let miss = self.rasterise_miss(key, format, px);
        self.frame_work.spend(self.raster.outlines.take_spent());
        let found = match miss {
            Miss::Drawn(raster) => {
                self.frame_work.spend(NEW_GLYPH_WORK);
                self.keep(key, raster)
            }
            Miss::Retired => {
                // Its text goes to the next font once the host lays it out again. The count went
                // with the panic, so it is charged what its glyph could have cost at most.
                let color = format.has_color().then(|| ColorWork::of_glyph(px).left());
                self.frame_work
                    .spend(Work::of_glyph(px).left() + color.unwrap_or(0));
                self.fonts.note_retired();
                None
            }
            Miss::Nothing => None,
        };
        self.frame_work.spend(self.atlas.take_work());
        if let Some(color) = &mut self.color_atlas {
            self.frame_work.spend(color.take_work());
        }
        self.frame_work.end_glyph();
        found
    }

    /// The entry of the glyph of `key` at another sub-pixel position, less than a pixel away,
    /// for the frames until its own is drawn: a line that moves sideways needs new positions of
    /// letters it already shows, and does not vanish for them.
    fn other_bucket(&mut self, key: GlyphKey) -> Option<AtlasEntry> {
        other_buckets(key).find_map(|key| self.atlas.get(key))
    }

    /// Puts what `key` was rasterised to in its atlas: the entry and whether it is in the color
    /// atlas, or `None`, remembered, when it does not fit.
    fn keep(&mut self, key: GlyphKey, raster: Raster) -> Option<(AtlasEntry, bool)> {
        match raster {
            Raster::Grey(bmp) => {
                let refused = Unpackable::of(&self.atlas, &bmp);
                let entry = self.atlas.insert(key, bmp);
                if entry.is_none() {
                    self.remember_unpackable(key, refused);
                }
                entry.map(|e| (e, false))
            }
            Raster::Missing => {
                if self.colorless == Colorless::No {
                    self.colorless = Colorless::Pending;
                }
                self.atlas.insert(key, blank_bitmap()).map(|e| (e, false))
            }
            Raster::Refused => {
                // Blank wherever it is drawn: its cost is not paid again for another bucket.
                for subpx_x in 0..SUBPIXEL_BUCKETS {
                    self.atlas
                        .insert(GlyphKey { subpx_x, ..key }, blank_bitmap());
                }
                self.atlas.get(key).map(|e| (e, false))
            }
            Raster::TooBig => {
                self.remember_unpackable(key, Unpackable::too_big(true));
                None
            }
            Raster::OutlineTooBig => {
                self.remember_unpackable(key, Unpackable::too_big(false));
                None
            }
            Raster::Color(bmp) => {
                let frame = self.atlas.frame();
                let sizes = self.color_atlas_sizes;
                let packs_first = self.frame_work.is_bounded();
                let color = self.color_atlas.get_or_insert_with(|| {
                    let mut c = GlyphAtlas::new_color(sizes.0, sizes.1);
                    c.set_frame(frame);
                    c.set_packs_first(packs_first);
                    c
                });
                let refused = Unpackable::of(color, &bmp);
                let entry = color.insert(key, bmp);
                if entry.is_none() {
                    self.remember_unpackable(key, refused);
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
            // A grey glyph's own fill makes this check, so its outline is read once. A color
            // glyph's outline is read here, as one that cannot be painted falls back to it.
            let too_big =
                color && too_big_for_grey(model, key.glyph, px, look.embolden, max, outlines);
            (look, too_big)
        }) else {
            return gone(font);
        };
        if too_big {
            return Miss::Drawn(Raster::OutlineTooBig);
        }
        let request = RasterRequest {
            glyph: key.glyph,
            px,
            bucket: key.subpx_x,
            weight: key.weight,
            format,
            max_grey_px: max,
        };
        let raster = rasterise(font, &mut self.raster, &request, &look);
        #[cfg(test)]
        {
            self.rasterised += usize::from(!matches!(raster, Some(Raster::OutlineTooBig)));
        }
        match raster {
            Some(raster) => Miss::Drawn(raster),
            None => gone(font),
        }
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
    /// with a clear queued for each GPU texture, and the outline rasteriser's lists and
    /// fill grid wiped), then each font's model parsed again, which drops the caches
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
    /// which hold the last glyph's outline, are overwritten and freed, and so is the grid the
    /// outlines are filled in, which holds zeros after each fill. The next frame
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
        self.unpackable_bound = room::UNPACKABLE_KEPT;
        // The atlas holds no icon now, so their ids can start over.
        self.icons.clear();
        self.frame_work.forget_owed();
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
    ///
    /// A line that lies wholly outside the scene's clip is skipped: its glyphs are not looked
    /// up or rasterised. The line's box spans its start, its width and its glyphs' positions,
    /// grown by 4 font sizes on every side, so ink reaching out of the line is still drawn;
    /// ink reaching further than that is drawn only while the box meets the clip. With no clip
    /// pushed every line is drawn.
    ///
    /// Of a line that lies in the clip in part, the glyphs whose pen is as far outside are skipped
    /// too.
    ///
    /// Under a frame's budget ([`TextPainter::begin_frame`]) a line that needs a glyph past it is
    /// left out whole. A text whose size changes from frame to frame needs new glyphs in each; one
    /// drawn at another `scale` needs none.
    pub fn draw_layout_scaled(
        &mut self,
        scene: &mut Scene,
        layout: &TextLayout,
        origin: (f32, f32),
        scale: f32,
        color: Rgba,
    ) {
        self.draw_lines(scene, layout, origin, scale, (color, false), None);
    }

    /// Draws a [`TextLayout`] as [`TextPainter::draw_layout_scaled`] does, for a text that is drawn
    /// frame after frame: `turn`, which the caller keeps for this text and gives back each time,
    /// tells the painter what became of it in the frame before. Under a frame's budget two kinds
    /// of text go on when it is spent, with a second and smaller one that they share (a third of
    /// [`FirstDraws::Frame`]'s):
    ///
    /// - one that was on screen, whole, in the frame before and has at most 64 glyphs: a label
    ///   whose letters or weight change does not vanish because a page above it is new;
    /// - of the texts that waited in the frame before, when there were several, the one drawn
    ///   last, whatever its length: the texts of a dialog over a page that takes many frames come
    ///   one in each frame, from the last.
    pub fn draw_text_layout(
        &mut self,
        scene: &mut Scene,
        layout: &TextLayout,
        origin: (f32, f32),
        scale: f32,
        color: Rgba,
        turn: &mut TextTurn,
    ) {
        self.draw_lines(scene, layout, origin, scale, (color, false), Some(turn));
    }

    /// Draws a [`TextLayout`] as [`TextPainter::draw_text_layout`] does, for a field that is
    /// edited: under a frame's budget a line is drawn with the glyphs it has, as the line somebody
    /// types in must not vanish for the one letter that is new. It counts as on screen from its
    /// first frame.
    pub fn draw_field_layout(
        &mut self,
        scene: &mut Scene,
        layout: &TextLayout,
        origin: (f32, f32),
        scale: f32,
        color: Rgba,
        turn: &mut TextTurn,
    ) {
        self.draw_lines(scene, layout, origin, scale, (color, true), Some(turn));
    }

    /// The lines of `layout` that can show inside the scene's clip, in `color`, as a field's or
    /// not.
    fn draw_lines(
        &mut self,
        scene: &mut Scene,
        layout: &TextLayout,
        origin: (f32, f32),
        scale: f32,
        (color, is_field): (Rgba, bool),
        turn: Option<&mut TextTurn>,
    ) {
        if !origin.0.is_finite() || !origin.1.is_finite() || !scale.is_finite() || scale <= 0.0 {
            return;
        }
        let clip = scene.clip();
        let zoom = (scale != 1.0).then_some(Zoom {
            anchor: origin,
            scale,
        });
        let frame = self.atlas.frame();
        let run = Run {
            px: layout.px,
            weight: layout.weight,
            zoom,
            color,
            is_field,
            goes_first: turn
                .as_deref()
                .is_some_and(|turn| self.frame_work.goes_first(turn, layout, frame)),
        };
        let (mut is_drawn, mut waits) = (false, false);
        for line in &layout.lines {
            // A zoomed line is placed about `(0, 0)` and each quad is then moved to `origin`.
            let baseline_origin = match zoom {
                None => (origin.0, origin.1 + line.baseline),
                Some(_) => (0.0, line.baseline),
            };
            let part = clip::shown_part(clip, line, baseline_origin, layout.px, zoom);
            #[cfg(test)]
            let part = if self.draw_every_line {
                ShownPart::All
            } else {
                part
            };
            let pens = match part {
                ShownPart::None => continue,
                ShownPart::All => None,
                ShownPart::Within(pens) => Some(pens),
            };
            is_drawn = true;
            waits |= self.push_glyphs(scene, &line.glyphs, baseline_origin, run, pens);
        }
        let is_shown = is_drawn && (is_field || !waits);
        self.frame_work.note_text(turn, frame, is_shown, waits);
    }
}

/// The keys of the glyph of `key` at the other sub-pixel positions.
fn other_buckets(key: GlyphKey) -> impl Iterator<Item = GlyphKey> {
    (1..SUBPIXEL_BUCKETS)
        .flat_map(move |d| [key.subpx_x.checked_sub(d), key.subpx_x.checked_add(d)])
        .flatten()
        .filter(|&subpx_x| subpx_x < SUBPIXEL_BUCKETS)
        .map(move |subpx_x| GlyphKey { subpx_x, ..key })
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

/// How the glyphs of a line are drawn: the size and weight they were shaped at, their scale and
/// colour, whether they are a field's, which is drawn with the glyphs it has, and whether new ones
/// may go on past the frame's budget.
#[derive(Clone, Copy)]
struct Run {
    px: f32,
    weight: u16,
    zoom: Option<Zoom>,
    color: Rgba,
    is_field: bool,
    goes_first: bool,
}

/// Pushes the quad of one glyph: `uv` of its atlas, drawn at `bounds` before the run's scale.
fn push_quad(scene: &mut Scene, uv: Rect, bounds: Rect, in_color: bool, run: &Run) {
    let bounds = run.zoom.map_or(bounds, |z| z.apply(bounds));
    if in_color {
        scene.push_color_glyph(ColorGlyph {
            bounds,
            uv,
            opacity: run.color.3,
        });
    } else {
        scene.push_glyph(Glyph {
            bounds,
            uv,
            color: run.color,
        });
    }
}

/// What the painter has of a glyph.
enum Found {
    /// Its atlas entry, and whether it is in the color atlas.
    Entry(AtlasEntry, bool),
    /// Nothing, and nothing to wait for: its font is gone, or it does not fit.
    Nothing,
    /// Nothing until a later frame draws it.
    Waits,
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

/// Whether the outline of `glyph` at `px` in `font` (the font at the weight drawn), emboldened
/// by `embolden`, is too big for a grey atlas of at most `max` px a side, judged from the
/// outline's control box (read-fonts' `ControlBoundsSink`, the box of every point drawn, curves'
/// control points included) before any bitmap is made: a huge glyph would otherwise allocate
/// its whole bitmap only to be refused by the atlas. A glyph without an outline is not too big.
/// `scratch` lends read-fonts its working memory.
pub(crate) fn too_big_for_grey(
    font: &read_fonts::model::Font,
    glyph: u16,
    px: f32,
    embolden: f32,
    max: u32,
    scratch: &mut OutlineScratch,
) -> bool {
    use crate::raster::work::{OutlineReader, Read};
    let gid = read_fonts::types::GlyphId::new(u32::from(glyph));
    let mut sink = read_fonts::model::glyph::outline::ControlBoundsSink::new();
    let work = Work::of_reading();
    let read =
        OutlineReader::new(font).draw(gid, Some(px), |size| scratch.memory(size), &work, &mut sink);
    scratch.note_spent(work.spent());
    // An outline that is refused here is refused where it is drawn too.
    if read != Read::Drawn {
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
