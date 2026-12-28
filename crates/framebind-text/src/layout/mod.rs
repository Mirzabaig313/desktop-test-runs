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

/// Initial side of the grey atlas in px (1 MiB).
const GREY_ATLAS_INITIAL_PX: u32 = 1024;
/// Largest side of the grey atlas in px (4 MiB).
pub(crate) const MAX_GREY_ATLAS_PX: u32 = 2048;

/// Initial side of the colour atlas in px (1 MiB of RGBA).
const COLOR_ATLAS_INITIAL_PX: u32 = 512;
/// Largest side of the colour atlas in px (4 MiB).
pub(crate) const MAX_COLOR_ATLAS_PX: u32 = 1024;

/// Cost of a new glyph besides its pixels and its outline, in units of [`crate::raster::work`].
const NEW_GLYPH_WORK: u64 = 500;

/// Whether a colour glyph has come out with neither colour nor an outline (see
/// [`TextPainter::emoji_without_color`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Colorless {
    No,
    Pending,
    Reported,
}

/// Shapes text and pushes pixel-aligned glyph quads into a [`Scene`]. Ordinary glyphs go to a grey
/// atlas and are tinted with the text colour. Colour glyphs (emoji) go to a colour atlas, made on
/// the first one, and only the text colour's alpha applies to them.
///
/// The GPU needs both atlases. Hosts take [`TextPainter::take_uploads`] and call
/// [`TextPainter::reupload_all`] for a new texture.
pub struct TextPainter {
    fonts: FontCollection,
    /// For plain text only.
    shaper: Shaper,
    paras: ParaCache,
    atlas: GlyphAtlas,
    color_atlas: Option<GlyphAtlas>,
    /// [`Font::color_format`] by font id, read on first use.
    color_formats: Vec<Option<ColorFormat>>,
    raster: RasterScratch,
    color_atlas_sizes: (u32, u32),
    /// Glyphs and icons that did not fit in their atlas, so that they are not rasterised again
    /// every frame.
    unpackable: HashMap<AtlasKey, Unpackable>,
    /// The length at which that list drops its old entries.
    unpackable_bound: usize,
    /// The grey atlas's generation when it last lost more than a sixteenth of its entries at once.
    /// A letter drawn from another sub-pixel position tries for its own once after that.
    places_since: u64,
    colorless: Colorless,
    /// The ids icons are keyed by in the atlas.
    icons: IconIds,
    frame_work: FrameWork,
    #[cfg(test)]
    rasterised: usize,
    #[cfg(test)]
    icon_rasters: usize,
    /// Draws the lines outside the clip too, as a reference for the skip.
    #[cfg(test)]
    draw_every_line: bool,
}

impl TextPainter {
    /// A painter with one font and no fallback. Its atlas starts at 1024 px and grows to at most
    /// 2048 px.
    pub fn new(font: Font) -> Self {
        TextPainter::with_atlas(font, GREY_ATLAS_INITIAL_PX, MAX_GREY_ATLAS_PX)
    }

    /// A painter with one font and no fallback, whose square grey atlas starts at `initial` px and
    /// grows to at most `max` px. A `max` of 0 counts as 1, and `initial` is held to 1..=`max`.
    pub fn with_atlas(font: Font, initial: u32, max: u32) -> Self {
        TextPainter::from_parts(FontCollection::single(font), GlyphAtlas::new(initial, max))
    }

    /// A painter that picks a font per run from `fonts`. Its atlas starts at 1024 px and grows to
    /// at most 2048 px.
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

    /// Starts a frame. Call it once, before anything is drawn. Without it every new glyph is drawn
    /// at once.
    ///
    /// With [`FirstDraws::Frame`] or [`FirstDraws::Window`] a frame rasterises new glyphs until
    /// their counted work reaches its budget. A line that needs a glyph after that is left out of
    /// the scene, whole, and [`owes_glyphs`](Self::owes_glyphs) returns true. Draw the same text in
    /// the next frame and it comes. Layouts, sizes and caret positions do not wait.
    ///
    /// Work is counted and not timed, so the same frames give the same scenes on every device. A
    /// scene built again in the same frame goes on with what is left. Icons count but never wait,
    /// so many new ones can leave no budget for glyphs.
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

    /// Whether another frame can draw something that this one left out. Draw the same frame again
    /// until it is false. What is missing then cannot be drawn: the atlas is full of glyphs in use,
    /// or a font has retired. Always false after [`FirstDraws::All`].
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

    /// The grey atlas. Its [`GlyphAtlas::begin_frame`] does not renew the budget for new glyphs.
    /// Use [`TextPainter::begin_frame`].
    pub fn atlas_mut(&mut self) -> &mut GlyphAtlas {
        &mut self.atlas
    }

    /// The colour atlas, once a colour glyph has been drawn.
    pub fn color_atlas(&self) -> Option<&GlyphAtlas> {
        self.color_atlas.as_ref()
    }

    /// Returns true once, after a glyph of a `COLR` font could not be painted and had no outline
    /// either, so the emoji is missing. A host calls it after each frame to log one warning. An
    /// emoji drawn as its outline is not reported.
    pub fn emoji_without_color(&mut self) -> bool {
        if self.colorless == Colorless::Pending {
            self.colorless = Colorless::Reported;
            return true;
        }
        false
    }

    /// Changes whenever either atlas moves or drops entries. Compare it before and after building a
    /// scene, and rebuild the scene once if it changed.
    pub fn atlas_generation(&self) -> u64 {
        let color = self.color_atlas.as_ref().map_or(0, GlyphAtlas::generation);
        self.atlas.generation().wrapping_add(color)
    }

    /// Takes the queued uploads of both atlases, each marked with its texture.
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

    /// Queues every glyph of both atlases again. Call it whenever the GPU textures are recreated:
    /// they must start as zeros, since rows without a glyph are not sent.
    pub fn reupload_all(&mut self) {
        // Gives glyphs that did not fit another try.
        self.unpackable.clear();
        self.atlas.reupload_all();
        if let Some(color) = &mut self.color_atlas {
            color.reupload_all();
        }
    }

    /// Draws `text` at the regular weight with its baseline-left corner at `origin`, in physical
    /// px. Glyphs that do not fit in the atlas are skipped.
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

    /// Draws `icon`, tinted with `color`, as a square as wide as `rect`'s shorter side (physical
    /// px), centred in it and placed on whole pixels.
    ///
    /// The mask's side is rounded up to an even number, so an animated size makes at most one mask
    /// per 2 px. A mask is rasterised once per icon and side. A rect that is not finite, or under
    /// half a pixel wide, draws nothing.
    ///
    /// Returns a problem the first time an icon cannot be drawn: its mask would be larger than a
    /// quarter of the atlas's largest side, or its path data is malformed (or holds more than 4,096
    /// commands or 64 KiB). Later calls draw nothing and return `None`.
    pub fn draw_icon(
        &mut self,
        scene: &mut Scene,
        icon: &IconData,
        rect: Rect,
        color: Rgba,
    ) -> Option<IconProblem> {
        self.draw_icon_scaled(scene, icon, rect, 1.0, color)
    }

    /// Draws `icon` as [`TextPainter::draw_icon`] does, with `rect` the box after scaling by
    /// `scale`.
    ///
    /// The mask is the one for the unscaled box, so every step of an animated scale uses the same
    /// mask, drawn `scale` times as large and not snapped to whole pixels. At a `scale` of exactly
    /// 1 the icon is placed on whole pixels and may move by under a pixel. A `scale` that is not
    /// finite or not above 0 draws nothing.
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
        // Reported once per icon, whatever the size.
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
                // Malformed at one size is malformed at all sizes.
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
                            // The atlas is full. Tried again in a frame or two.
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

    #[cfg(test)]
    pub(crate) fn rasterised(&self) -> usize {
        self.rasterised
    }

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

    /// Pushes the quads of a line's glyphs, rasterising new ones. When a glyph waits for a later
    /// frame it pushes none, unless `run.is_field`, and returns true. `origin` is the baseline-left
    /// corner of the line. Glyphs whose pen is outside `pens` are skipped.
    fn push_glyphs(
        &mut self,
        scene: &mut Scene,
        glyphs: &[ShapedGlyph],
        origin: (f32, f32),
        run: Run,
        pens: Option<Pens>,
    ) -> bool {
        let px_q = (run.px * 4.0).round().clamp(0.0, f32::from(u16::MAX)) as u16;
        // The colour atlas ages with the grey one, which the caller advances once a frame.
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
            // Bitmaps cannot be shifted by a fraction of a pixel, so colour fonts use one bucket.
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
            // After one glyph waits, the rest are still looked up, which marks those in the atlas
            // as used and keeps them there.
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

    /// The glyph's atlas entry. Rasterises it on a miss while the budget lasts, which is larger for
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
        // The glyph has a stand-in and only a little room has come. That room is for letters that
        // are missing. A page would otherwise get its own positions one by one, packing the atlas
        // for each.
        if let Room::MayHaveCome(refused) = room
            && self.frame_work.is_bounded()
            && !refused.is_before(self.places_since)
            && let Some(entry) = self.other_bucket(key)
        {
            self.frame_work.lack_place();
            return Found::Entry(entry, false);
        }
        let is_spent = self.frame_work.is_spent(goes_first);
        // While lines wait, a letter with a stand-in leaves them the budget.
        if (is_spent || self.frame_work.owed_lines())
            && let Some(entry) = self.other_bucket(key)
        {
            self.frame_work.owe_letter();
            return Found::Entry(entry, false);
        }
        // Its line was already drawn without it, so the line does not vanish for the retry.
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
        // Glyphs that this frame has not used are gone from the page, or are drawn further down.
        // The next frame knows, and the line waits for it.
        let atlas = self.atlas_of(refused.color);
        refused.holds_line = !is_missed
            && self.frame_work.is_bounded()
            && atlas.is_some_and(GlyphAtlas::may_make_room_later);
        self.without_room(key, refused)
    }

    /// What to draw for a glyph that found no room, when none has come since.
    fn without_room(&mut self, key: GlyphKey, mut refused: Unpackable) -> Found {
        if refused.is_too_big {
            return Found::Nothing;
        }
        if !self.frame_work.is_bounded() {
            self.frame_work.lack_room(refused.color);
            return Found::Nothing;
        }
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

    /// Rasterises a glyph, puts it in its atlas and charges the frame for it. Returns the entry and
    /// whether it is in the colour atlas, or `None` when it cannot be drawn.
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
                // The text goes to the next font once the host lays it out again. The count was
                // lost with the panic, so the glyph is charged the most it could have cost.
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

    /// The entry of the same glyph at another sub-pixel position, less than a pixel away. It stands
    /// in until its own is drawn, so that a line that moves sideways does not vanish.
    fn other_bucket(&mut self, key: GlyphKey) -> Option<AtlasEntry> {
        other_buckets(key).find_map(|key| self.atlas.get(key))
    }

    /// Puts a raster in its atlas. Returns the entry and whether it is in the colour atlas, or
    /// `None`, remembered, when it does not fit.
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

    /// Rasterises `key` at `px`. An outline that cannot fit the grey atlas is found before a bitmap
    /// is allocated.
    fn rasterise_miss(&mut self, key: GlyphKey, format: ColorFormat, px: f32) -> Miss {
        // Shaping loaded the font, and only a panic in its model retires it. A retired primary font
        // stays in its slot and draws nothing.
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
        // Faces with colour glyphs are never emboldened, not even when they fall back to an
        // outline.
        let color = format != ColorFormat::Mono;
        let max = self.atlas.max_size();
        let outlines = &mut self.raster.outlines;
        let Some((look, too_big)) = font.call_at(key.weight, |model| {
            let look = weight::raster(model, key.weight, px, color);
            // A grey glyph's own fill makes this check, so its outline is read once. A colour glyph
            // needs it here, because it may fall back to its outline.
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

    /// Lays `text` out in lines, left to right, with no bidirectional reordering. Sizes are
    /// physical px.
    ///
    /// A `max_width` of `None`, NaN or positive infinity means no wrapping, and a negative one
    /// counts as 0. A style whose `px` is not finite and positive gives an empty layout.
    ///
    /// Shaped paragraphs are cached, except those of a [`TextStyle::sensitive`] text.
    /// [`TextPainter::clear_text_caches`] wipes the cache. Glyphs are rasterised when the layout is
    /// drawn, not here.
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

    /// Wipes and frees every cached paragraph, the shaper's buffer and the fonts' shape plans. All
    /// of them tell what text was laid out. A host calls this under memory pressure. [`Self::wipe`]
    /// calls it too.
    ///
    /// Layouts the host keeps are its own to drop.
    pub fn clear_text_caches(&mut self) {
        self.paras.forget();
        // The buffer holds the last plain run's glyph ids, which map back to the text. Replacing it
        // also gives the memory back.
        self.shaper.wipe();
        self.shaper = Shaper::new();
        self.fonts.clear_shape_plans();
    }

    /// Wipes everything the painter keeps of the text it drew: [`Self::clear_text_caches`],
    /// [`Self::clear_glyphs`] and the caches in each font's model. For an app's lock, sign-out and
    /// move to the background.
    ///
    /// The next frame lays out and rasterises everything again. Layouts the host keeps are its own
    /// to drop.
    pub fn wipe(&mut self) {
        self.clear_text_caches();
        self.clear_glyphs();
        self.fonts.renew_models();
    }

    /// Wipes every rasterised glyph and icon: both atlases, their GPU textures (through a queued
    /// clear) and the rasteriser's buffers. The set of glyphs drawn tells what text was shown, so
    /// the tables of keys are freed too.
    ///
    /// The atlas generation changes, so a scene built across the call has to be built again.
    pub fn clear_glyphs(&mut self) {
        self.atlas.clear();
        if let Some(color) = &mut self.color_atlas {
            color.clear();
        }
        // A cleared table would keep the keys in its memory.
        drop(std::mem::take(&mut self.unpackable));
        self.unpackable_bound = room::UNPACKABLE_KEPT;
        // The atlas holds no icon now, so the ids can start over.
        self.icons.clear();
        self.frame_work.forget_owed();
        // They hold the last glyph's outline.
        self.raster.outlines.wipe();
    }

    /// How many shaped paragraphs and runs are cached, for tests of a host's clearing.
    pub fn cached_paragraphs(&self) -> usize {
        self.paras.len()
    }

    #[cfg(test)]
    pub(crate) fn kept_shaper(&self) -> &Shaper {
        &self.shaper
    }

    #[cfg(test)]
    pub(crate) fn paras_mut(&mut self) -> &mut ParaCache {
        &mut self.paras
    }

    /// Takes the font reading thread's answers (see [`FontCollection::read_in_background`]). Call
    /// it once a frame, before layout.
    ///
    /// Returns true when any arrived, or when a font retired. Text may then come out in other
    /// fonts, so the host lays every text out again. Cached paragraphs are dropped.
    pub fn poll_fonts(&mut self) -> bool {
        let changed = self.fonts.poll();
        if changed {
            self.paras.clear();
        }
        changed
    }

    /// Whether a later [`Self::poll_fonts`] will return true: the font reading thread owes an
    /// answer, or a font retired. A host that draws on demand keeps frames coming until then.
    pub fn fonts_pending(&self) -> bool {
        self.fonts.is_pending() || self.fonts.has_unseen_retirement()
    }

    /// Draws `layout` with its top-left corner at `origin`, in physical px. A non-finite origin
    /// draws nothing.
    pub fn draw_layout(
        &mut self,
        scene: &mut Scene,
        layout: &TextLayout,
        origin: (f32, f32),
        color: Rgba,
    ) {
        self.draw_layout_scaled(scene, layout, origin, 1.0, color);
    }

    /// Draws `layout` `scale` times as large about `origin`.
    ///
    /// The glyphs are those of the layout's own size, sampled as scaled pictures, so nothing is
    /// laid out or rasterised again while `scale` and `origin` change. At a `scale` of exactly 1
    /// this is [`TextPainter::draw_layout`], where the origin picks the sub-pixel positions, so a
    /// glyph may move by under a pixel. A non-finite origin, or a `scale` that is not finite or not
    /// above 0, draws nothing.
    ///
    /// Lines outside the scene's clip are skipped, and so are the glyphs of a line that lie outside
    /// it, with a margin of 4 font sizes for ink that reaches out.
    ///
    /// Under a frame's budget ([`TextPainter::begin_frame`]) a line that needs a glyph past it is
    /// left out whole. Animate `scale` rather than the font size, which needs new glyphs in each
    /// frame.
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

    /// Draws `layout` as [`TextPainter::draw_layout_scaled`] does, for a text that is drawn frame
    /// after frame. The caller keeps `turn` for this text and passes it each time.
    ///
    /// When a frame's budget is spent, two kinds of text may use a second, smaller one:
    ///
    /// - a text of at most 64 glyphs that was on screen, whole, in the frame before, so that a
    ///   label that changes does not vanish because the page above it is new;
    /// - the last of several texts that waited in the frame before, so that a dialog over a new
    ///   page appears.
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

    /// Draws `layout` as [`TextPainter::draw_text_layout`] does, for a field that is edited. Its
    /// lines are drawn with the glyphs they have, so that the line being typed in does not vanish
    /// for one new letter.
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

    /// Draws the lines of `layout` that can show inside the scene's clip.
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
            // A zoomed line is placed about `(0, 0)`, and each quad is then moved to `origin`.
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

fn other_buckets(key: GlyphKey) -> impl Iterator<Item = GlyphKey> {
    (1..SUBPIXEL_BUCKETS)
        .flat_map(move |d| [key.subpx_x.checked_sub(d), key.subpx_x.checked_add(d)])
        .flatten()
        .filter(|&subpx_x| subpx_x < SUBPIXEL_BUCKETS)
        .map(move |subpx_x| GlyphKey { subpx_x, ..key })
}

/// The side of the box that `drawn` was scaled from. Multiplying by the scale and dividing again is
/// not exact in `f32`, and one ulp of error would pick another mask for a side halfway between two
/// mask sizes. Snapping to 1/64 px gives the same mask at every step of a scale.
fn unscaled_side(drawn: f32, scale: f32) -> f32 {
    if scale == 1.0 {
        return drawn;
    }
    const GRID: f32 = 64.0;
    (drawn / scale * GRID).round() / GRID
}

/// A run drawn scaled: its glyphs are placed relative to `(0, 0)`, and each quad is moved to
/// `anchor + scale * quad`.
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

/// How the glyphs of a line are drawn. `px` and `weight` are those they were shaped at.
#[derive(Clone, Copy)]
struct Run {
    px: f32,
    weight: u16,
    zoom: Option<Zoom>,
    color: Rgba,
    is_field: bool,
    goes_first: bool,
}

/// Pushes the quad of one glyph. `bounds` is before the run's scale.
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

enum Found {
    /// The atlas entry, and whether it is in the colour atlas.
    Entry(AtlasEntry, bool),
    /// Nothing, and nothing to wait for.
    Nothing,
    /// Nothing until a later frame draws it.
    Waits,
}

enum Miss {
    Drawn(Raster),
    /// The font retired while the glyph was read.
    Retired,
    /// The font is gone or was retired before.
    Nothing,
}

/// Whether the outline of `glyph`, emboldened by `embolden`, is too big for a grey atlas of at most
/// `max` px a side. Checked on the control box, before a huge bitmap is allocated only to be
/// refused. A glyph without an outline is not too big.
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
    // One pixel of antialiasing, one of sub-pixel shift, and the strength of the bold on each edge.
    let grow = 2.0 + 2.0 * embolden;
    let w = b.x_max - b.x_min + grow;
    let h = b.y_max - b.y_min + grow;
    !(w < max as f32 && h < max as f32)
}

#[cfg(test)]
mod tests;
