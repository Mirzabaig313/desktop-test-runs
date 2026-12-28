//! Converts pixels to sRGB from the ICC profiles that photos carry.
//!
//! Read are profiles of versions 2 and 4 made of three primaries and three curves, or of one grey
//! curve. Any other or malformed profile is ignored, and the picture is taken as sRGB. A hostile
//! profile can cause wrong colours, but no panic.

/// A longer profile is ignored.
pub(crate) const MAX_PROFILE_BYTES: usize = 64 * 1024;

const HEADER_BYTES: usize = 128;
/// A tag table entry: signature, offset, size.
const TAG_ENTRY_BYTES: usize = 12;
/// 1.0 as a 16.16 fixed-point number.
const FIXED_ONE: f32 = 65_536.0;

/// From the profile connection space (XYZ under D50) to linear sRGB: the inverse of the primaries
/// in sRGB's own ICC profiles (0x6fa2, 0x38f5, 0x0390; 0x6299, 0xb785, 0x18da; 0x24a0, 0x0f84,
/// 0xb6cf, each over 65,536).
const LINEAR_SRGB_FROM_XYZ: [[f32; 3]; 3] = [
    [3.134_112_2, -1.617_392_5, -0.490_633_4],
    [-0.978_787_3, 1.916_279_6, 0.033_454_71],
    [0.071_983_04, -0.228_985_85, 1.405_385_1],
];

/// How far a profile may differ and still count as sRGB. Profiles named sRGB differ in their
/// rounding.
const SRGB_MATRIX_TOLERANCE: f32 = 1.0 / 256.0;
const SRGB_LEVEL_TOLERANCE: u8 = 1;

/// The colour type of the file, before its pixels became RGBA.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StoredColor {
    Grey,
    Rgb,
}

pub(crate) struct ColorConversion {
    steps: Steps,
}

enum Steps {
    /// One table for every channel, for grey pictures.
    Levels(Box<[u8; 256]>),
    Matrix(Box<MatrixSteps>),
}

struct MatrixSteps {
    linear: [[f32; 256]; 3],
    to_srgb: [[f32; 3]; 3],
    encoder: SrgbEncoder,
}

impl ColorConversion {
    /// `None` when there is nothing to convert: the profile is sRGB, is ignored, or is a grey
    /// profile in a coloured picture.
    pub(crate) fn from_profile(profile: &[u8], stored: StoredColor) -> Option<Self> {
        let profile = whole_profile(profile)?;
        let steps = match profile.get(16..20)? {
            b"RGB " => matrix_steps(profile)?,
            b"GRAY" if stored == StoredColor::Grey => grey_steps(profile)?,
            _ => return None,
        };
        Some(Self { steps })
    }

    /// Converts whole RGBA pixels in place, not premultiplied. Alpha stays. Colours outside sRGB
    /// are clipped.
    pub(crate) fn convert_row(&self, rgba: &mut [u8]) {
        let (pixels, _) = rgba.as_chunks_mut::<4>();
        match &self.steps {
            Steps::Levels(levels) => {
                for [red, green, blue, _] in pixels {
                    for channel in [red, green, blue] {
                        *channel = levels[usize::from(*channel)];
                    }
                }
            }
            Steps::Matrix(steps) => {
                for [red, green, blue, _] in pixels {
                    [*red, *green, *blue] = steps.convert([*red, *green, *blue]);
                }
            }
        }
    }
}

impl MatrixSteps {
    fn convert(&self, [red, green, blue]: [u8; 3]) -> [u8; 3] {
        let red = self.linear[0][usize::from(red)];
        let green = self.linear[1][usize::from(green)];
        let blue = self.linear[2][usize::from(blue)];
        self.to_srgb.map(|row| {
            self.encoder
                .level(row[0] * red + row[1] * green + row[2] * blue)
        })
    }

    fn is_srgb(&self) -> bool {
        let is_near_identity = self.to_srgb.iter().enumerate().all(|(row, numbers)| {
            numbers.iter().enumerate().all(|(column, number)| {
                let own = if row == column { 1.0 } else { 0.0 };
                (number - own).abs() <= SRGB_MATRIX_TOLERANCE
            })
        });
        is_near_identity
            && self
                .linear
                .iter()
                .all(|curve| keeps_levels(&self.encoder.levels(curve)))
    }
}

fn keeps_levels(levels: &[u8; 256]) -> bool {
    (0..=u8::MAX)
        .zip(levels)
        .all(|(own, level)| own.abs_diff(*level) <= SRGB_LEVEL_TOLERANCE)
}

/// The profile cut to the size it names, if it is of a known version and class and connects through
/// XYZ.
fn whole_profile(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.len() > MAX_PROFILE_BYTES {
        return None;
    }
    let size = usize_at(bytes, 0)?;
    let profile = bytes.get(..size)?;
    let is_known = matches!(profile.get(8)?, 2 | 4)
        && matches!(profile.get(12..16)?, b"mntr" | b"scnr" | b"prtr" | b"spac")
        && profile.get(20..24)? == b"XYZ "
        && profile.get(36..40)? == b"acsp";
    is_known.then_some(profile)
}

fn matrix_steps(profile: &[u8]) -> Option<Steps> {
    let red = xyz(tag(profile, b"rXYZ")?)?;
    let green = xyz(tag(profile, b"gXYZ")?)?;
    let blue = xyz(tag(profile, b"bXYZ")?)?;
    let linear = [
        linear_levels(tag(profile, b"rTRC")?)?,
        linear_levels(tag(profile, b"gTRC")?)?,
        linear_levels(tag(profile, b"bTRC")?)?,
    ];
    let to_srgb = LINEAR_SRGB_FROM_XYZ.map(|row| {
        [red, green, blue].map(|color| row[0] * color[0] + row[1] * color[1] + row[2] * color[2])
    });
    let steps = MatrixSteps {
        linear,
        to_srgb,
        encoder: SrgbEncoder::new(),
    };
    (!steps.is_srgb()).then(|| Steps::Matrix(Box::new(steps)))
}

fn grey_steps(profile: &[u8]) -> Option<Steps> {
    let linear = linear_levels(tag(profile, b"kTRC")?)?;
    let levels = SrgbEncoder::new().levels(&linear);
    (!keeps_levels(&levels)).then(|| Steps::Levels(Box::new(levels)))
}

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*bytes.get(offset..)?.first_chunk()?))
}

fn usize_at(bytes: &[u8], offset: usize) -> Option<usize> {
    let number = u32::from_be_bytes(*bytes.get(offset..)?.first_chunk()?);
    usize::try_from(number).ok()
}

/// A signed 16.16 fixed-point number.
fn fixed_at(bytes: &[u8], offset: usize) -> Option<f32> {
    let number = i32::from_be_bytes(*bytes.get(offset..)?.first_chunk()?);
    Some(number as f32 / FIXED_ONE)
}

fn tag<'a>(profile: &'a [u8], signature: &[u8; 4]) -> Option<&'a [u8]> {
    let count = usize_at(profile, HEADER_BYTES)?;
    let entries = profile
        .get(HEADER_BYTES + 4..)?
        .get(..count.checked_mul(TAG_ENTRY_BYTES)?)?;
    let entry = entries
        .as_chunks::<TAG_ENTRY_BYTES>()
        .0
        .iter()
        .find(|entry| entry.starts_with(signature))?;
    let offset = usize_at(entry, 4)?;
    profile.get(offset..offset.checked_add(usize_at(entry, 8)?)?)
}

fn xyz(tag: &[u8]) -> Option<[f32; 3]> {
    if !tag.starts_with(b"XYZ ") {
        return None;
    }
    Some([fixed_at(tag, 8)?, fixed_at(tag, 12)?, fixed_at(tag, 16)?])
}

/// The linear value of each 8-bit level under a curve tag.
fn linear_levels(tag: &[u8]) -> Option<[f32; 256]> {
    let curve = Curve::read(tag)?;
    let mut linear = [0.0; 256];
    for (level, value) in (0..=u8::MAX).zip(&mut linear) {
        *value = curve.value(f32::from(level) / 255.0).clamp(0.0, 1.0);
    }
    Some(linear)
}

enum Curve<'a> {
    Identity,
    Gamma(f32),
    /// Two or more points at even steps from 0 to 1.
    Table(&'a [[u8; 2]]),
    Formula(Formula),
}

/// `(a * x + b) ^ gamma + e` from `d` on, and `c * x + f` below it. Covers the five kinds of a
/// parametric curve, with defaults for the numbers a kind leaves out.
#[derive(Default)]
struct Formula {
    gamma: f32,
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl<'a> Curve<'a> {
    fn read(tag: &'a [u8]) -> Option<Self> {
        match tag.get(..4)? {
            b"curv" => Self::read_points(tag),
            b"para" => Formula::read(tag).map(Self::Formula),
            _ => None,
        }
    }

    fn read_points(tag: &'a [u8]) -> Option<Self> {
        let count = usize_at(tag, 8)?;
        let points = tag.get(12..)?.get(..count.checked_mul(2)?)?;
        match count {
            0 => Some(Self::Identity),
            1 => {
                let gamma = f32::from(u16_at(points, 0)?) / 256.0;
                (gamma > 0.0).then_some(Self::Gamma(gamma))
            }
            _ => Some(Self::Table(points.as_chunks().0)),
        }
    }

    /// `x` is from 0 to 1.
    fn value(&self, x: f32) -> f32 {
        match self {
            Self::Identity => x,
            Self::Gamma(gamma) => x.powf(*gamma),
            Self::Table(points) => table_value(points, x),
            Self::Formula(formula) => formula.value(x),
        }
    }
}

/// Interpolates linearly between the two points around `x`.
fn table_value(points: &[[u8; 2]], x: f32) -> f32 {
    let point = |index: usize| f32::from(u16::from_be_bytes(points[index])) / 65_535.0;
    let last = points.len() - 1;
    let place = x * last as f32;
    let below = (place as usize).min(last);
    let above = (below + 1).min(last);
    let share = place - below as f32;
    point(below) + (point(above) - point(below)) * share
}

impl Formula {
    fn read(tag: &[u8]) -> Option<Self> {
        let kind = u16_at(tag, 8)?;
        let number = |index: usize| fixed_at(tag, 12 + index * 4);
        let gamma = number(0)?;
        let mut formula = Self {
            gamma,
            a: 1.0,
            ..Self::default()
        };
        if kind > 0 {
            formula.a = number(1)?;
            formula.b = number(2)?;
        }
        match kind {
            0 => {}
            // Both change over where `a * x + b` is 0.
            1 | 2 => {
                formula.d = -formula.b / formula.a;
                if kind == 2 {
                    formula.e = number(3)?;
                    formula.f = formula.e;
                }
            }
            3 | 4 => {
                formula.c = number(3)?;
                formula.d = number(4)?;
                if kind == 4 {
                    formula.e = number(5)?;
                    formula.f = number(6)?;
                }
            }
            _ => return None,
        }
        (gamma > 0.0 && formula.d.is_finite()).then_some(formula)
    }

    fn value(&self, x: f32) -> f32 {
        if x >= self.d {
            (self.a * x + self.b).max(0.0).powf(self.gamma) + self.e
        } else {
            self.c * x + self.f
        }
    }
}

/// Entries of the first-guess table over the linear range.
const GUESSES: usize = 4_096;

/// Encodes linear values to the nearest sRGB level.
struct SrgbEncoder {
    /// The linear value from which the next level is nearer.
    level_ends: [f32; 256],
    /// The level at the start of each step, or one below it. A step is shorter than the shortest
    /// level, so a search from here takes at most two steps.
    guesses: [u8; GUESSES],
}

impl SrgbEncoder {
    fn new() -> Self {
        let mut level_ends = [f32::INFINITY; 256];
        for (level, end) in (0..u8::MAX).zip(&mut level_ends) {
            *end = linear_from_srgb((f32::from(level) + 0.5) / 255.0);
        }
        let mut guesses = [0; GUESSES];
        let mut level = 0;
        for (step, guess) in guesses.iter_mut().enumerate() {
            // Half a step early, so rounding in `level` never lands past the guess.
            let start = (step as f32 - 0.5) / (GUESSES - 1) as f32;
            level = level_from(&level_ends, level, start);
            *guess = level;
        }
        Self {
            level_ends,
            guesses,
        }
    }

    fn level(&self, linear: f32) -> u8 {
        let linear = linear.clamp(0.0, 1.0);
        let guess = self.guesses[(linear * (GUESSES - 1) as f32) as usize];
        level_from(&self.level_ends, guess, linear)
    }

    fn levels(&self, curve: &[f32; 256]) -> [u8; 256] {
        curve.map(|linear| self.level(linear))
    }
}

/// Searches upwards from `level`, which must not be above the answer.
fn level_from(level_ends: &[f32; 256], mut level: u8, linear: f32) -> u8 {
    while linear >= level_ends[usize::from(level)] {
        level += 1;
    }
    level
}

/// The sRGB curve (IEC 61966-2-1), from stored to linear.
fn linear_from_srgb(value: f32) -> f32 {
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}
