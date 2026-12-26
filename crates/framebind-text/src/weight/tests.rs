use super::*;
use crate::font::Font;
use crate::test_support::{
    fvar_table, latin_bytes, variable_latin_bytes, with_table, with_wght_axis,
};

fn font(bytes: &[u8]) -> Font {
    Font::from_bytes(bytes.to_vec(), 0).expect("font")
}

/// [`raster`] of `bytes`' face at `weight`, as rasterising reads it: on the face's instance at
/// the weight when it has a usable axis, on the face as it is otherwise.
fn raster_at(bytes: &[u8], weight: u16, px: f32, color: bool) -> Raster {
    font(bytes)
        .call_at(weight, |model| raster(model, weight, px, color))
        .expect("the font reads")
}

/// The normalized coordinate (F2Dot14) of `bytes`' one axis at `weight`, as rasterising reads it:
/// that of the face's instance at the weight when it has a usable axis, none otherwise.
fn coords_at(bytes: &[u8], weight: u16) -> Vec<i16> {
    let first = font(bytes)
        .call_at(weight, |model| {
            model.normalized_coords().first().map(|c| c.to_bits())
        })
        .expect("the font reads");
    first.into_iter().collect()
}

/// `bytes` with its `OS/2` weight class set to `weight`.
fn with_os2_weight(bytes: &[u8], weight: u16) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let tables = usize::from(u16::from_be_bytes([out[4], out[5]]));
    for t in 0..tables {
        let rec = 12 + 16 * t;
        if &out[rec..rec + 4] == b"OS/2" {
            let at = u32::from_be_bytes([out[rec + 8], out[rec + 9], out[rec + 10], out[rec + 11]])
                as usize;
            out[at + 4..at + 6].copy_from_slice(&weight.to_be_bytes());
        }
    }
    out
}

/// An `avar` table for one axis with these (from, to) records.
fn avar_table(map: &[(i16, i16)]) -> Vec<u8> {
    let mut t = Vec::new();
    for v in [1u16, 0, 0, 1, map.len() as u16] {
        t.extend(v.to_be_bytes());
    }
    for &(from, to) in map {
        t.extend(from.to_be_bytes());
        t.extend(to.to_be_bytes());
    }
    t
}

#[test]
fn static_faces_are_emboldened_from_600_when_two_grades_lighter() {
    let bytes = latin_bytes();
    assert_eq!(
        font(&bytes).call(os2_weight),
        Some(400),
        "the fixture is regular"
    );
    for w in [0, MIN, 100, REGULAR, 599] {
        assert_eq!(raster_at(&bytes, w, 48.0, false), Raster::default(), "{w}");
    }
    for w in [600, BOLD, MAX, u16::MAX] {
        let r = raster_at(&bytes, w, 48.0, false);
        assert_eq!(coords_at(&bytes, w), Vec::<i16>::new(), "no axis to set");
        assert_eq!(
            r.embolden, 1.0,
            "{w}: a 24th of 48 px in all, a 48th a side"
        );
    }
    // A face that is already semibold needs two more grades.
    let semibold = with_os2_weight(&bytes, 600);
    assert_eq!(raster_at(&semibold, 700, 48.0, false).embolden, 0.0);
    assert_eq!(raster_at(&semibold, 800, 48.0, false).embolden, 1.0);
    // A weight class of 0 counts as the lightest weight.
    let zero = with_os2_weight(&bytes, 0);
    assert_eq!(raster_at(&zero, 600, 48.0, false).embolden, 1.0);
    // No size, no stroke.
    for px in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(raster_at(&bytes, BOLD, px, false).embolden, 0.0, "{px}");
    }
    assert_eq!((clamp(0), clamp(500), clamp(u16::MAX)), (MIN, 500, MAX));
}

#[test]
fn color_faces_are_never_emboldened() {
    let bytes = latin_bytes();
    for w in [600, BOLD, MAX] {
        assert_eq!(raster_at(&bytes, w, 48.0, true), Raster::default());
    }
}

#[test]
fn variable_faces_are_set_on_their_axis() {
    let bytes = variable_latin_bytes();
    // The regular weight is the axis default: nothing to set.
    assert_eq!(raster_at(&bytes, REGULAR, 48.0, false), Raster::default());
    // 700 is 0.6 of the way from 400 to 900, in F2Dot14 by OpenType's rule: 0.6 in 16.16 is
    // 39322 (rounded), which rounds to 9831 in 2.14. ttf-parser, which rasterising read before
    // the font model, truncated 0.6 x 16384 to 9830; shaping has used 9831 since it moved to
    // the model.
    let bold = raster_at(&bytes, BOLD, 48.0, false);
    assert_eq!(coords_at(&bytes, BOLD), [9831]);
    assert_eq!(bold.embolden, 0.0, "the axis reaches it");
    // 1000 is past the axis's end, so the end, which is within two grades.
    assert_eq!(raster_at(&bytes, MAX, 48.0, false), Raster::default());
    assert_eq!(coords_at(&bytes, MAX), [16384]);
    assert_eq!(coords_at(&bytes, 100), [-16384]);
    // An axis that ends two grades short of the weight is set to its end and emboldened.
    let short = with_wght_axis(100, 400, 500);
    let r = raster_at(&short, BOLD, 48.0, false);
    assert_eq!(coords_at(&short, BOLD), [16384]);
    assert_eq!(r.embolden, 1.0);
    // Shaping shapes with the same instance.
    let shaping = font(&bytes).call(|model| instance(model, BOLD).normalized_coords()[0].to_bits());
    assert_eq!(shaping, Some(9831));
}

#[test]
fn broken_axes_leave_the_face_static() {
    // A default outside the range, or a range turned around: `wght_axis` widens the range to
    // take the default in, as ttf-parser did, so no end is at zero distance from it, and
    // read-fonts' instance panics at none of them.
    // The coordinates are OpenType's rounding of each normalized value (see
    // `variable_faces_are_set_on_their_axis`): ttf-parser truncated them to 9830 and -4818.
    for ((min, default, max), want) in [
        ((400, 400, 100), vec![]),
        ((500, 400, 900), vec![9831]),
        ((100, 950, 900), vec![-4819]),
        ((900, 900, 900), vec![]),
    ] {
        let bytes = with_wght_axis(min, default, max);
        for w in [MIN, REGULAR, BOLD, MAX] {
            raster_at(&bytes, w, 48.0, false);
        }
        assert_eq!(coords_at(&bytes, BOLD), want);
    }
    // An `avar` map that does not run from -1 to 1 overflowed ttf-parser's `i16` sums, and
    // ttf-parser interpolated between records in `i32`, which a record outside -1..=1 or out
    // of order overflows (the last map, at 700: "attempt to multiply with overflow"). Such a
    // map leaves the face static (`wght_axis`).
    let fvar = with_wght_axis(100, 400, 900);
    for map in [
        vec![(-16384, 32767)],
        vec![(-32768, 0), (16384, 16384)],
        vec![(-16384, -16384), (0, 0)],
        vec![(-16384, -16384), (16384, 16384), (0, 0), (16384, 16384)],
        vec![(-16384, -16384), (0, 32767), (16384, 16384)],
        vec![(-16384, -16384), (-32768, -32768), (16384, 32767)],
    ] {
        let bytes = with_table(&fvar, b"avar", &avar_table(&map));
        for w in [MIN, 100, BOLD, MAX] {
            let coords = coords_at(&bytes, w);
            assert!(coords.is_empty(), "{map:?} {w}");
        }
    }
    // A well-formed map is used.
    let map = [(-16384, -16384), (0, 0), (8192, 12288), (16384, 16384)];
    let bytes = with_table(&fvar, b"avar", &avar_table(&map));
    assert_eq!(coords_at(&bytes, 650), [12288], "0.5 maps to 0.75");
    // An empty map leaves the axis as it is.
    let bytes = with_table(&fvar, b"avar", &avar_table(&[]));
    assert_eq!(coords_at(&bytes, BOLD), [9831]);
}

#[test]
fn faces_without_hvar_are_static() {
    // rustybuzz took a variable face's advance without `HVAR` from its bounding box, adding
    // `x_min` and `x_max` as `i16` (a broken box overflows): such a face is drawn as a static
    // one, emboldened.
    let bytes = with_table(&latin_bytes(), b"fvar", &fvar_table(100, 400, 900));
    assert!(!font(&bytes).call(has_wght_axis).expect("the font reads"));
    assert_eq!(raster_at(&bytes, BOLD, 48.0, false).embolden, 1.0);
    assert!(coords_at(&bytes, BOLD).is_empty());
}

/// A variable face keeps an instance per weight it shaped at, at most
/// [`MAX_WEIGHT_INSTANCES`], the oldest replaced; a weight it keeps is not built again, and
/// every weight shapes as a newly opened font shapes it. A static face keeps none.
#[test]
fn weight_instances_are_kept_up_to_their_bound() {
    use crate::font::{Font, instance_builds};
    use crate::shape::{ShapeConfig, Shaper, shape_run};
    let advance = |font: &Font, weight: u16| {
        let config = ShapeConfig::paragraph(32.0, weight, true);
        shape_run(&mut Shaper::new(), font, 0, "Network", config).advance
    };
    let fresh = || Font::from_bytes(variable_latin_bytes(), 0).expect("font");
    let font = fresh();
    let weights: Vec<u16> = (0..MAX_WEIGHT_INSTANCES as u16 + 2)
        .map(|k| 100 + 50 * k)
        .collect();
    for &weight in &weights {
        assert_eq!(
            advance(&font, weight),
            advance(&fresh(), weight),
            "{weight}"
        );
        assert!(font.kept_instances() <= MAX_WEIGHT_INSTANCES);
    }
    assert_eq!(font.kept_instances(), MAX_WEIGHT_INSTANCES);
    let builds = instance_builds();
    let newest = weights[weights.len() - 1];
    advance(&font, newest);
    assert_eq!(
        instance_builds(),
        builds,
        "a kept weight is not built again"
    );
    // The first two weights were replaced: shaping at the first builds it again.
    assert_eq!(advance(&font, weights[0]), advance(&fresh(), weights[0]));
    assert_eq!(
        instance_builds(),
        builds + 2,
        "built here and in the fresh font"
    );
    let static_face = Font::from_bytes(latin_bytes(), 0).expect("font");
    advance(&static_face, BOLD);
    assert_eq!(static_face.kept_instances(), 0);
}
