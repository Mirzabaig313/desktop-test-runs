//! Font weight: text drawn heavier or lighter than its face (a system bold-text setting). A
//! face with a `wght` axis is set to the weight, for shaping (its advances change) and for
//! rasterising (its outlines change). A face without one keeps its outlines and advances, and is
//! emboldened when it is much lighter than the weight asked for, as Android does. Color glyphs
//! never change.
//!
//! Every variation decision is made here, on the font model: whether a face's axis is usable
//! (`has_wght_axis`); shaping (`shape/mod.rs`) and outlines (`raster/outline.rs`) use the
//! model's instance at the weight (`instance`, kept in `Instances`), and rasterising
//! (`layout/mod.rs`) takes the synthetic bold and the instance's coordinates (`raster`).

use read_fonts::TableProvider;
use read_fonts::model;
use read_fonts::types::Tag;

/// The regular weight: [`crate::TextStyle`]'s default.
pub const REGULAR: u16 = 400;
/// The bold weight.
pub const BOLD: u16 = 700;
/// The lightest weight; lighter ones count as this.
pub const MIN: u16 = 1;
/// The heaviest weight; heavier ones count as this.
pub const MAX: u16 = 1000;

/// Android's synthetic bold (Minikin's `computeFakery`): a face is emboldened when the weight
/// asked for is semibold or heavier and two grades (200) or more above what the face reaches.
const FAKE_BOLD_FROM: u16 = 600;
const FAKE_BOLD_GAP: f32 = 200.0;

const WGHT: Tag = Tag::new(b"wght");

/// `weight` held to [`MIN`]..=[`MAX`].
pub(crate) fn clamp(weight: u16) -> u16 {
    weight.clamp(MIN, MAX)
}

/// How a face's glyphs are rasterised at one weight and size.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Raster {
    /// The normalized variation coordinates (F2Dot14) of the face's instance at the weight, one
    /// per axis, for swash's scaler (color bitmaps and `COLR` v0 layers); empty for its default
    /// instance. Outlines take the instance itself.
    pub coords: Vec<i16>,
    /// Synthetic bold: how far `raster/embolden.rs` moves each outline edge, in px; 0 for none.
    pub embolden: f32,
}

impl crate::font::Detached for Raster {}

/// The most weight instances a font keeps for shaping and outlines ([`Instances`]): a weight
/// past them replaces the oldest, which is built again when its weight comes back. Apps use a
/// few weights (regular, bold, and those a bold-text setting moves them to).
pub(crate) const MAX_WEIGHT_INSTANCES: usize = 8;

/// The instances of a variable font's model at the weights it shaped or drew outlines at,
/// oldest first, at most [`MAX_WEIGHT_INSTANCES`]. Each is the font at one `wght`; they share
/// the font's tables and the shaper's layout data, so an instance holds only its location's
/// values.
#[derive(Default)]
pub(crate) struct Instances {
    kept: Vec<(u16, model::Font)>,
}

impl Instances {
    /// The instance at `weight` (as [`clamp`] gives it), when one is kept.
    pub(crate) fn get(&self, weight: u16) -> Option<&model::Font> {
        self.kept.iter().find(|(w, _)| *w == weight).map(|(_, f)| f)
    }

    /// Keeps `font` as the instance at `weight`, and hands back the instance it replaces, the
    /// oldest, when [`MAX_WEIGHT_INSTANCES`] are kept, for the caller to drop outside its lock.
    pub(crate) fn keep(&mut self, weight: u16, font: model::Font) -> Option<model::Font> {
        let oldest = (self.kept.len() >= MAX_WEIGHT_INSTANCES).then(|| self.kept.remove(0).1);
        self.kept.push((weight, font));
        oldest
    }

    /// How many instances are kept.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.kept.len()
    }
}

/// `font` at `weight` on its `wght` axis: the shaper reads its advances (`HVAR`, `gvar`'s
/// phantom points) and its varied layout tables there. The model holds the value to the
/// axis's range and maps it through `avar`. Only for a face [`has_wght_axis`] accepts.
pub(crate) fn instance(font: &model::Font, weight: u16) -> model::Font {
    font.instance_builder()
        .variations([(WGHT, f32::from(clamp(weight)))])
        .build()
}

/// Whether `font` has a `wght` axis that can be varied safely (see [`wght_axis`]): shaping
/// and outlines then use an [`instance`] per weight, and otherwise the font as it is.
pub(crate) fn has_wght_axis(font: &model::Font) -> bool {
    wght_axis(font).is_some()
}

/// How glyphs of `font`, the font at `weight` (its [`instance`] there when it has a usable
/// `wght` axis, the font as it is otherwise), come out at `weight` and `px`: at the instance's
/// coordinates, and emboldened when the weight is [`FAKE_BOLD_FROM`] or more and
/// [`FAKE_BOLD_GAP`] or more above what the face reaches (the end of its axis, or its own
/// `OS/2` weight), unless it has `color` glyphs, which never are.
pub(crate) fn raster(font: &model::Font, weight: u16, px: f32, color: bool) -> Raster {
    let weight = clamp(weight);
    let wanted = f32::from(weight);
    let reached = match wght_axis(font) {
        // Not `clamp`, which would panic on a range turned around (`wght_axis` makes none).
        Some((min, max)) => wanted.min(max).max(min),
        None => f32::from(clamp(os2_weight(font))),
    };
    let fake = !color && weight >= FAKE_BOLD_FROM && wanted - reached >= FAKE_BOLD_GAP;
    let coords = font
        .normalized_coords()
        .iter()
        .map(|c| c.to_bits())
        .collect();
    Raster {
        coords,
        embolden: if fake { embolden_strength(px) } else { 0.0 },
    }
}

/// The face's `OS/2` weight class, and 400 when it has no `OS/2` table that ttf-parser read
/// ([`crate::font::os2`]): ttf-parser's rule, which the rasteriser followed before the font
/// model.
fn os2_weight(font: &model::Font) -> u16 {
    crate::font::os2(font).map_or(REGULAR, |os2| os2.us_weight_class())
}

/// Synthetic bold's strength at `px`: Android's Skia emboldens through FreeType
/// (`FT_Outline_Embolden`), growing an outline by a 24th of the size in all. swash's
/// `embolden` moves each edge by its strength, so the outline grows by twice that.
fn embolden_strength(px: f32) -> f32 {
    if px.is_finite() && px > 0.0 {
        px / 48.0
    } else {
        0.0
    }
}

/// The range of the face's `wght` axis, widened to take its default in (as ttf-parser read
/// `fvar`, so no end of it is on the wrong side of the default), if the face can be varied
/// safely; otherwise the face is treated as static (and emboldened).
///
/// - It must have an `HVAR`. Without one, a varied glyph's advance comes from its outline:
///   rustybuzz took it from the bounding box, adding `x_min` and `x_max` as `i16`, which a
///   broken box overflows. With the rule off (2026-12-12), a face with an `fvar` and no
///   `HVAR` shapes and draws at 100 to 900 with no panic, but that fixture's boxes are sound:
///   no test shows that harfrust's outline advance is safe on a broken box, so the rule stays.
///   Real variable system fonts (Roboto, Noto) have one.
/// - Any `avar` map for it must follow the spec: empty, or records whose `from` and `to`
///   coordinates are all within -1..=1, `from` in ascending order from -1 to 1. ttf-parser
///   added them as `i16` and interpolated between them in `i32`, which other maps overflow,
///   panicking a debug build. With the rule off (2026-12-12), harfrust and read-fonts shape at
///   100 to 900 on every broken map with no panic. Shaping, outlines and these reads all run
///   inside the font model's panic boundary now; the rule stays until a test shows read-fonts'
///   outlines at such a map (spec §6.2).
fn wght_axis(font: &model::Font) -> Option<(f32, f32)> {
    const ONE: i16 = 16384;
    let axes = font.axes();
    let axis = axes.get_by_tag(WGHT)?;
    let tables = font.tables();
    tables.hvar().ok()?;
    // ttf-parser skipped an `avar` whose map count is not the axis count.
    if let Ok(avar) = tables.avar()
        && u32::from(avar.axis_count()) == axes.len()
    {
        let map = avar
            .axis_segment_maps()
            .iter()
            .nth(usize::try_from(axis.index()).ok()?)?
            .ok()?;
        let records = map.axis_value_maps();
        let within = |c: i16| (-ONE..=ONE).contains(&c);
        let records_fit = records
            .iter()
            .all(|r| within(r.from_coordinate().to_bits()) && within(r.to_coordinate().to_bits()));
        let ascending = records
            .windows(2)
            .all(|w| w[0].from_coordinate() <= w[1].from_coordinate());
        let spans = match (records.first(), records.last()) {
            (Some(first), Some(last)) => {
                records.len() >= 2
                    && first.from_coordinate().to_bits() == -ONE
                    && last.from_coordinate().to_bits() == ONE
            }
            // An empty map leaves the axis as it is.
            _ => true,
        };
        if !(records_fit && ascending && spans) {
            return None;
        }
    }
    let default = axis.default_value();
    Some((axis.min_value().min(default), axis.max_value().max(default)))
}

#[cfg(test)]
mod tests;
