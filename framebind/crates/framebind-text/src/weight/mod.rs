//! Font weight. A face with a usable `wght` axis is set to the weight for shaping and rasterising.
//! Any other face keeps its outlines and advances, and is emboldened when it is much lighter than
//! the weight asked for, as on Android. Colour glyphs never change.

use read_fonts::TableProvider;
use read_fonts::model;
use read_fonts::types::Tag;

/// The regular weight, the default of [`crate::TextStyle`].
pub const REGULAR: u16 = 400;
/// The bold weight.
pub const BOLD: u16 = 700;
/// The lightest weight. Lower values are raised to it.
pub const MIN: u16 = 1;
/// The heaviest weight. Higher values are lowered to it.
pub const MAX: u16 = 1000;

/// Minikin's `computeFakery`: a face is emboldened when the weight asked for is at least 600 and at
/// least 200 above what the face reaches.
const FAKE_BOLD_FROM: u16 = 600;
const FAKE_BOLD_GAP: f32 = 200.0;

const WGHT: Tag = Tag::new(b"wght");

pub(crate) fn clamp(weight: u16) -> u16 {
    weight.clamp(MIN, MAX)
}

/// What rasterising needs besides the instance at the weight.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Raster {
    /// How far each outline edge moves outwards, in px. 0 for none.
    pub embolden: f32,
}

impl crate::font::Detached for Raster {}

/// Weight instances a font keeps. One more replaces the oldest.
pub(crate) const MAX_WEIGHT_INSTANCES: usize = 8;

/// The instances of a variable font at the weights in use, oldest first. They share the font's
/// tables and the shaper's layout data.
#[derive(Default)]
pub(crate) struct Instances {
    kept: Vec<(u16, model::Font)>,
}

impl Instances {
    /// `weight` is one [`clamp`] returned.
    pub(crate) fn get(&self, weight: u16) -> Option<&model::Font> {
        self.kept.iter().find(|(w, _)| *w == weight).map(|(_, f)| f)
    }

    /// Returns the oldest instance when it had to go, so that the caller drops it outside its lock.
    pub(crate) fn keep(&mut self, weight: u16, font: model::Font) -> Option<model::Font> {
        let oldest = (self.kept.len() >= MAX_WEIGHT_INSTANCES).then(|| self.kept.remove(0).1);
        self.kept.push((weight, font));
        oldest
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.kept.len()
    }
}

/// `font` at `weight` on its `wght` axis. Only for a face [`has_wght_axis`] accepts.
pub(crate) fn instance(font: &model::Font, weight: u16) -> model::Font {
    font.instance_builder()
        .variations([(WGHT, f32::from(clamp(weight)))])
        .build()
}

/// Whether `font` has a `wght` axis that can be varied safely. See [`wght_axis`].
pub(crate) fn has_wght_axis(font: &model::Font) -> bool {
    wght_axis(font).is_some()
}

/// The synthetic bold for `font`, which is already the [`instance`] at `weight` when it has a
/// usable axis.
pub(crate) fn raster(font: &model::Font, weight: u16, px: f32, color: bool) -> Raster {
    let weight = clamp(weight);
    // This runs for each glyph, so the axis is read only where it decides.
    if color || weight < FAKE_BOLD_FROM {
        return Raster { embolden: 0.0 };
    }
    let wanted = f32::from(weight);
    let reached = match wght_axis(font) {
        // `clamp` would panic on a reversed range.
        Some((min, max)) => wanted.min(max).max(min),
        None => f32::from(clamp(os2_weight(font))),
    };
    let fake = wanted - reached >= FAKE_BOLD_GAP;
    Raster {
        embolden: if fake { embolden_strength(px) } else { 0.0 },
    }
}

/// The face's `OS/2` weight class, or 400 without a readable `OS/2` table.
fn os2_weight(font: &model::Font) -> u16 {
    crate::font::os2(font).map_or(REGULAR, |os2| os2.us_weight_class())
}

/// Android's Skia emboldens through `FT_Outline_Embolden`, which grows an outline by a 24th of the
/// size in all. Here each edge moves by the strength, so half of that.
fn embolden_strength(px: f32) -> f32 {
    if px.is_finite() && px > 0.0 {
        px / 48.0
    } else {
        0.0
    }
}

/// The range of the `wght` axis, widened to include its default, or `None` when the face cannot be
/// varied safely and counts as static:
///
/// - Without an `HVAR`, a varied advance comes from the glyph's bounding box, which can be broken.
///   Real variable system fonts have an `HVAR`.
/// - An `avar` map must follow the spec: empty, or coordinates within -1..=1 with `from` ascending
///   from -1 to 1. Outlines at a broken map are not tested.
fn wght_axis(font: &model::Font) -> Option<(f32, f32)> {
    const ONE: i16 = 16384;
    let axes = font.axes();
    let axis = axes.get_by_tag(WGHT)?;
    let tables = font.tables();
    tables.hvar().ok()?;
    // An `avar` whose map count is not the axis count is ignored.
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
            // An empty map leaves the axis unchanged.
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
