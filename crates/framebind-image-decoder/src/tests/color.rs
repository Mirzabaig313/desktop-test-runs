//! Expected colours come from the formulas of ICC.1 and IEC 61966-2-1, worked out by hand or with a
//! calculator in the comments, never from the module under test. sRGB's curve, from linear `l` to
//! stored `s`: `12.92 l` up to 0.0031308, else `1.055 l^(1/2.4) - 0.055`; a level is `255 s`.

use crate::color::{ColorConversion, MAX_PROFILE_BYTES, StoredColor};

/// The primaries of sRGB's own profiles under D50, as 16.16 numbers.
const SRGB: [[i32; 3]; 3] = [
    [0x6fa2, 0x38f5, 0x0390],
    [0x6299, 0xb785, 0x18da],
    [0x24a0, 0x0f84, 0xb6cf],
];
/// The primaries of Apple's Display P3 profile.
const DISPLAY_P3: [[i32; 3]; 3] = [
    [0x83df, 0x3dbf, -0x45],
    [0x4abf, 0xb137, 0x0ab9],
    [0x2838, 0x110b, 0xc8b9],
];

type Tag = ([u8; 4], Vec<u8>);

fn fixed(number: f64) -> i32 {
    (number * 65_536.0).round() as i32
}

/// A `para` tag: the kind of formula, then its numbers.
fn formula(kind: u16, numbers: &[i32]) -> Vec<u8> {
    let mut tag = b"para\0\0\0\0".to_vec();
    tag.extend(kind.to_be_bytes());
    tag.extend([0, 0]);
    tag.extend(numbers.iter().flat_map(|number| number.to_be_bytes()));
    tag
}

/// A `curv` tag with these points.
fn points(points: &[u16]) -> Vec<u8> {
    let mut tag = b"curv\0\0\0\0".to_vec();
    tag.extend((points.len() as u32).to_be_bytes());
    tag.extend(points.iter().flat_map(|point| point.to_be_bytes()));
    tag
}

/// sRGB's curve as the formula that version 4 profiles hold.
fn srgb_formula() -> Vec<u8> {
    let numbers = [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045];
    formula(3, &numbers.map(fixed))
}

fn primary(color: [i32; 3]) -> Vec<u8> {
    let mut tag = b"XYZ \0\0\0\0".to_vec();
    tag.extend(color.iter().flat_map(|number| number.to_be_bytes()));
    tag
}

/// A profile of this colour space with these tags, its data right after the tag table.
fn profile(space: &[u8; 4], tags: &[Tag]) -> Vec<u8> {
    let mut header = vec![0; 128];
    header[8] = 4;
    header[12..16].copy_from_slice(b"mntr");
    header[16..20].copy_from_slice(space);
    header[20..24].copy_from_slice(b"XYZ ");
    header[36..40].copy_from_slice(b"acsp");
    let mut table = (tags.len() as u32).to_be_bytes().to_vec();
    let mut data = Vec::new();
    let data_start = header.len() + 4 + tags.len() * 12;
    for (signature, body) in tags {
        table.extend(signature);
        table.extend(((data_start + data.len()) as u32).to_be_bytes());
        table.extend((body.len() as u32).to_be_bytes());
        data.extend(body);
    }
    let mut bytes = [header, table, data].concat();
    let size = bytes.len() as u32;
    bytes[..4].copy_from_slice(&size.to_be_bytes());
    bytes
}

fn rgb_tags(primaries: [[i32; 3]; 3], curve: &[u8]) -> Vec<Tag> {
    let [red, green, blue] = primaries;
    vec![
        (*b"rXYZ", primary(red)),
        (*b"gXYZ", primary(green)),
        (*b"bXYZ", primary(blue)),
        (*b"rTRC", curve.to_vec()),
        (*b"gTRC", curve.to_vec()),
        (*b"bTRC", curve.to_vec()),
    ]
}

fn rgb_profile(primaries: [[i32; 3]; 3], curve: &[u8]) -> Vec<u8> {
    profile(b"RGB ", &rgb_tags(primaries, curve))
}

/// Display P3 as photos carry it.
pub(super) fn display_p3() -> Vec<u8> {
    rgb_profile(DISPLAY_P3, &srgb_formula())
}

fn grey_profile(curve: Vec<u8>) -> Vec<u8> {
    profile(b"GRAY", &[(*b"kTRC", curve)])
}

/// What `color` becomes, with an alpha that has to stay.
fn converted(profile: &[u8], color: [u8; 3]) -> [u8; 3] {
    let conversion = ColorConversion::from_profile(profile, StoredColor::Rgb)
        .expect("the profile asks for a conversion");
    let [red, green, blue] = color;
    let mut pixel = [red, green, blue, 77];
    conversion.convert_row(&mut pixel);
    assert_eq!(pixel[3], 77, "alpha");
    [pixel[0], pixel[1], pixel[2]]
}

/// What the grey levels become under a grey profile with this curve.
fn grey<const N: usize>(curve: Vec<u8>, levels: [u8; N]) -> [u8; N] {
    let conversion = ColorConversion::from_profile(&grey_profile(curve), StoredColor::Grey)
        .expect("the profile asks for a conversion");
    levels.map(|level| {
        let mut pixel = [level, level, level, 9];
        conversion.convert_row(&mut pixel);
        assert_eq!(pixel, [pixel[0], pixel[0], pixel[0], 9]);
        pixel[0]
    })
}

fn is_ignored(profile: &[u8]) -> bool {
    [StoredColor::Grey, StoredColor::Rgb]
        .iter()
        .all(|stored| ColorConversion::from_profile(profile, *stored).is_none())
}

#[test]
fn an_srgb_profile_changes_nothing() {
    assert!(is_ignored(&rgb_profile(SRGB, &srgb_formula())));
    // The older form: 1,024 points of the same curve.
    let table: Vec<u16> = (0..1_024)
        .map(|point| {
            let stored = f64::from(point) / 1_023.0;
            let linear = if stored <= 0.04045 {
                stored / 12.92
            } else {
                ((stored + 0.055) / 1.055).powf(2.4)
            };
            (linear * 65_535.0).round() as u16
        })
        .collect();
    assert!(is_ignored(&rgb_profile(SRGB, &points(&table))));
    assert!(is_ignored(&grey_profile(points(&table))));
}

#[test]
fn a_display_p3_red_becomes_clipped_srgb() {
    // Linear sRGB = inverse(sRGB's primaries) * P3's primaries * linear P3. The product of the two
    // matrices is
    //    1.22491 -0.22509  0.00001
    //   -0.04209  1.04215  0.00003
    //   -0.01962 -0.07863  1.09799
    let p3 = rgb_profile(DISPLAY_P3, &srgb_formula());
    // Its columns are P3's own red, green and blue: past 1 or below 0, but for blue's red and
    // green, which are 0.05 and 0.1 of a level.
    assert_eq!(converted(&p3, [255, 0, 0]), [255, 0, 0]);
    assert_eq!(converted(&p3, [0, 255, 0]), [0, 255, 0]);
    assert_eq!(converted(&p3, [0, 0, 255]), [0, 0, 255]);
    // (200, 100, 50) is linear 0.57758, 0.12744, 0.03190, so 0.6788, 0.1085, 0.0137, which are the
    // levels 214.9, 92.6 and 31.0. (60, 120, 180) gives 30.1, 121.8 and 185.1.
    assert_eq!(converted(&p3, [200, 100, 50]), [215, 93, 31]);
    assert_eq!(converted(&p3, [60, 120, 180]), [30, 122, 185]);
}

#[test]
fn greys_stay_grey_under_display_p3() {
    // Every row of the product above adds up to 1.
    let p3 = rgb_profile(DISPLAY_P3, &srgb_formula());
    for level in 0..=u8::MAX {
        assert_eq!(converted(&p3, [level; 3]), [level; 3]);
    }
}

#[test]
fn a_grey_profile_decodes() {
    // A gamma of 1.8 (0x01cd / 256 = 1.80078): 64 is linear 0.0829, 128 is 0.2890, 200 is 0.6455,
    // the levels 81.3, 146.4 and 210.2.
    let gamma = points(&[0x01cd]);
    assert_eq!(
        grey(gamma.clone(), [0, 64, 128, 200, 255]),
        [0, 81, 146, 210, 255]
    );
    // A coloured picture has no use for a grey curve.
    let profile = grey_profile(gamma);
    assert!(ColorConversion::from_profile(&profile, StoredColor::Rgb).is_none());
}

#[test]
fn a_curve_of_points_is_interpolated() {
    // Points at 0, 1/2 and 1: 0, 1/4 and 1. 64 is 0.12549, 128 is 0.25294, 200 is 0.67647.
    let curve = points(&[0, 16_384, 65_535]);
    assert_eq!(grey(curve, [0, 64, 128, 200, 255]), [0, 99, 138, 215, 255]);
}

#[test]
fn a_curve_with_no_points_is_the_identity() {
    // The level is linear already: 10/255 is 55.8, 64/255 is 137.2, 128/255 is 187.8.
    assert_eq!(
        grey(points(&[]), [0, 10, 64, 128, 255]),
        [0, 56, 137, 188, 255]
    );
}

#[test]
fn a_version_4_curve_matches_its_formula() {
    const LEVELS: [u8; 5] = [0, 64, 128, 200, 255];
    let curve = |kind, numbers: &[f64]| {
        let numbers: Vec<i32> = numbers.iter().map(|number| fixed(*number)).collect();
        grey(formula(kind, &numbers), LEVELS)
    };
    // x^1.8
    assert_eq!(curve(0, &[1.8]), [0, 81, 146, 210, 255]);
    // (1.25 x - 0.25)^2 from x = 0.2, 0 below: 13.1, 105.4, 193.0.
    assert_eq!(curve(1, &[2.0, 1.25, -0.25]), [0, 13, 105, 193, 255]);
    // (x - 0.5)^2 + 0.125 from x = 0.5, 0.125 below: 99.1 up to the middle, 125.2, 164.8.
    assert_eq!(curve(2, &[2.0, 1.0, -0.5, 0.125]), [99, 99, 99, 125, 165]);
    // x^2 from x = 0.5, x / 2 below: 99.3, 137.5 (137.45), 205.7.
    let numbers = [2.0, 1.0, 0.0, 0.5, 0.5];
    assert_eq!(curve(3, &numbers), [0, 99, 137, 206, 255]);
    // x^2 - 0.125 from x = 0.5, x / 4 + 0.0625 below: 70.7, 99.2, 99.8, 185.9, 240.4.
    let numbers = [2.0, 1.0, 0.0, 0.25, 0.5, -0.125, 0.0625];
    assert_eq!(curve(4, &numbers), [71, 99, 100, 186, 240]);
}

#[test]
fn every_linear_value_gets_its_nearest_level() {
    // Through a grey table of two points, a straight line from `linear` to `linear`: every level
    // then has that linear value.
    for point in (0..=u16::MAX).step_by(7) {
        let linear = f64::from(point) / 65_535.0;
        let stored = if linear <= 0.0031308 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        let exact = stored * 255.0;
        // Halfway between two levels either is right.
        if (exact.fract() - 0.5).abs() < 1e-3 {
            continue;
        }
        assert_eq!(grey(points(&[point, point]), [3]), [exact.round() as u8]);
    }
}

#[test]
fn an_unknown_profile_reads_as_srgb() {
    let tags = rgb_tags(DISPLAY_P3, &srgb_formula());
    let known = profile(b"RGB ", &tags);
    assert!(!is_ignored(&known));
    // Ink, a colour space with three channels that is not RGB, and one with no meaning.
    for space in [b"CMYK", b"Lab ", b"\0\0\0\0"] {
        assert!(is_ignored(&profile(space, &tags)));
    }
    // The version, the class, the connection space and the mark.
    for (offset, value) in [(8, 5), (8, 0), (12, b'l'), (20, b'L'), (36, b'x')] {
        let mut other = known.clone();
        other[offset] = value;
        assert!(is_ignored(&other), "byte {offset}");
    }
    // Tables only.
    let table = (*b"A2B0", b"mft2\0\0\0\0".to_vec());
    assert!(is_ignored(&profile(b"RGB ", &[table])));
    assert!(is_ignored(&[]));
    assert!(is_ignored(b"not a profile"));
}

#[test]
fn a_profile_without_one_tag_is_ignored() {
    for missing in 0..6 {
        let mut tags = rgb_tags(DISPLAY_P3, &srgb_formula());
        tags.remove(missing);
        assert!(is_ignored(&profile(b"RGB ", &tags)), "tag {missing}");
    }
}

#[test]
fn a_cut_profile_is_ignored() {
    let whole = rgb_profile(DISPLAY_P3, &points(&[0, 20_000, 65_535]));
    for length in 0..whole.len() {
        let mut cut = whole[..length].to_vec();
        assert!(is_ignored(&cut), "{length} bytes");
        // The same with a size that tells the truth: the tags reach past the end.
        if let Some(size) = cut.first_chunk_mut() {
            *size = (length as u32).to_be_bytes();
        }
        assert!(is_ignored(&cut), "{length} bytes, resized");
    }
}

#[test]
fn a_lying_profile_size_is_ignored() {
    let whole = rgb_profile(DISPLAY_P3, &points(&[0, 20_000, 65_535]));
    let size = whole.len() as u32;
    // Past the file's end, and one byte short of the last curve, which is there all the same.
    for lie in [size + 1, u32::MAX, size - 1, 0] {
        let mut bytes = whole.clone();
        bytes[..4].copy_from_slice(&lie.to_be_bytes());
        assert!(is_ignored(&bytes), "size {lie}");
    }
}

#[test]
fn every_offset_past_the_end_is_ignored() {
    let whole = rgb_profile(DISPLAY_P3, &points(&[0, 20_000, 65_535]));
    let size = whole.len() as u32;
    for entry in 0..6 {
        let offset_at = 132 + entry * 12 + 4;
        for offset in [size - 1, size, size + 1, 0x7fff_ffff, 0x8000_0000, u32::MAX] {
            let mut bytes = whole.clone();
            bytes[offset_at..offset_at + 4].copy_from_slice(&offset.to_be_bytes());
            assert!(is_ignored(&bytes), "entry {entry}, offset {offset}");
        }
        for length in [0, 11, size, 0x7fff_ffff, 0x8000_0000, u32::MAX] {
            let mut bytes = whole.clone();
            bytes[offset_at + 4..offset_at + 8].copy_from_slice(&length.to_be_bytes());
            assert!(is_ignored(&bytes), "entry {entry}, length {length}");
        }
    }
}

#[test]
fn a_lying_count_is_ignored() {
    let whole = rgb_profile(DISPLAY_P3, &points(&[0, 20_000, 65_535]));
    // The count of tags. 0x1555_5556 entries of 12 bytes are 8 past the range of 32 bits.
    for count in [0, 1_000, 0x1555_5556, 0x8000_0000, u32::MAX] {
        let mut bytes = whole.clone();
        bytes[128..132].copy_from_slice(&count.to_be_bytes());
        assert!(is_ignored(&bytes), "{count} tags");
    }
    // The count of a curve's points; twice 0x8000_0001 is 2 past the range of 32 bits.
    for count in [4, 0x7fff_ffff, 0x8000_0001, u32::MAX] {
        let mut curve = points(&[0, 20_000, 65_535]);
        curve[8..12].copy_from_slice(&count.to_be_bytes());
        assert!(is_ignored(&grey_profile(curve)), "{count} points");
    }
}

#[test]
fn a_malformed_curve_is_ignored() {
    let one = fixed(1.0);
    let malformed = [
        Vec::new(),
        b"curv".to_vec(),
        b"text\0\0\0\0\0\0\0\0".to_vec(),
        points(&[0]),                          // a gamma of 0
        formula(0, &[]),                       // no gamma
        formula(0, &[0]),                      // a gamma of 0
        formula(0, &[-one]),                   // a gamma below 0
        formula(1, &[one, 0, one]),            // divides by 0
        formula(2, &[one, 0, 0, 0]),           // 0 divided by 0
        formula(3, &[one, one, 0, one]),       // one number short
        formula(4, &[one, one, 0, one, 0, 0]), // one number short
        formula(5, &[one; 7]),                 // no such kind
    ];
    for (index, curve) in malformed.into_iter().enumerate() {
        assert!(is_ignored(&grey_profile(curve)), "curve {index}");
    }
}

#[test]
fn extreme_numbers_convert_without_a_panic() {
    let extremes = [i32::MIN, i32::MIN + 1, -1, 0, 1, i32::MAX];
    let mut row: Vec<u8> = (0..=u8::MAX).flat_map(|level| [level; 4]).collect();
    for low in extremes {
        for high in extremes {
            let primaries = [[low, high, low], [high, low, high], [high; 3]];
            for kind in 0..5 {
                let curve = formula(kind, &[i32::MAX, high, low, high, low, high, low]);
                let bytes = rgb_profile(primaries, &curve);
                if let Some(conversion) = ColorConversion::from_profile(&bytes, StoredColor::Rgb) {
                    conversion.convert_row(&mut row);
                }
            }
        }
    }
    assert!((0..=u8::MAX).eq(row.chunks(4).map(|pixel| pixel[3])));
}

#[test]
fn a_profile_past_the_cap_is_ignored() {
    let mut bytes = rgb_profile(DISPLAY_P3, &srgb_formula());
    bytes.resize(MAX_PROFILE_BYTES, 0);
    assert!(!is_ignored(&bytes));
    bytes.push(0);
    assert!(is_ignored(&bytes));
}

#[test]
fn a_part_of_a_pixel_stays() {
    let p3 = rgb_profile(DISPLAY_P3, &srgb_formula());
    let conversion = ColorConversion::from_profile(&p3, StoredColor::Rgb).expect("not sRGB");
    let mut row = [200, 100, 50, 1, 200, 100, 50];
    conversion.convert_row(&mut row);
    assert_eq!(row, [215, 93, 31, 1, 200, 100, 50]);
    conversion.convert_row(&mut []);
}

/// The profiles above as seeds of the fuzz target `image_profile`. Each converts; with
/// `IMAGE_PROFILE_FUZZ_SEEDS` set, the files are written into that folder.
#[test]
fn profile_fuzz_seeds_convert_and_are_written() {
    let one = fixed(1.0);
    let seeds = [
        ("p3-formula", rgb_profile(DISPLAY_P3, &srgb_formula())),
        (
            "p3-points",
            rgb_profile(DISPLAY_P3, &points(&[0, 9_000, 65_535])),
        ),
        ("srgb-gamma", rgb_profile(SRGB, &points(&[0x01cd]))),
        ("grey-gamma", grey_profile(points(&[0x01cd]))),
        ("grey-identity", grey_profile(points(&[]))),
        (
            "grey-formula-1",
            grey_profile(formula(1, &[2 * one, one, -one / 4])),
        ),
        (
            "grey-formula-4",
            grey_profile(formula(4, &[2 * one, one, 0, one / 4, one / 2, 0, 9])),
        ),
    ];
    let folder = std::env::var_os("IMAGE_PROFILE_FUZZ_SEEDS").map(std::path::PathBuf::from);
    for (name, bytes) in seeds {
        assert!(!is_ignored(&bytes), "{name}");
        if let Some(folder) = &folder {
            std::fs::write(folder.join(name), bytes).expect("write a seed");
        }
    }
}
