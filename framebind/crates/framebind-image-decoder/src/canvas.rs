//! Turns source rows into the decoded picture: scaled down, in sRGB, premultiplied and upright.
//!
//! Each target pixel is the mean of the area it covers, on premultiplied colours, so the colour of
//! transparent pixels does not bleed into edges. Weights are integers: when a row of `w` pixels
//! becomes one of `t`, a source pixel is `t` units wide and a target pixel `w`. A source pixel then
//! falls into one or two target pixels and no weight is rounded.

use framebind_core::image::{ImageError, Zeroizing};
use framebind_host::picture_size::PIXEL_BYTES;

use crate::budget::{Budget, zeroed};
use crate::color::ColorConversion;
use crate::orientation::Orientation;

/// The layout of a row's 8-bit samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Samples {
    Grey,
    GreyAlpha,
    Rgb,
    Rgba,
    /// RGBA whose alpha is to be ignored.
    RgbUnused,
}

impl Samples {
    pub(crate) const fn pixel_bytes(self) -> u8 {
        match self {
            Samples::Grey => 1,
            Samples::GreyAlpha => 2,
            Samples::Rgb => 3,
            Samples::Rgba | Samples::RgbUnused => 4,
        }
    }
}

pub(crate) struct Canvas<'a> {
    source: (u32, u32),
    /// The target sides before the turn.
    scaled: (u32, u32),
    orientation: Orientation,
    colors: Option<ColorConversion>,
    budget: &'a Budget<'a>,
    /// A source row as RGBA, then reused for the scaled row.
    line: Zeroizing<Vec<u8>>,
    /// What one source row adds to each scaled pixel: premultiplied colour, and alpha.
    row_sums: Zeroizing<Vec<[u32; 4]>>,
    /// The scaled row so far.
    sums: Zeroizing<Vec<[u64; 4]>>,
    /// How many units the scaled row still takes.
    room: u32,
    rows_out: u32,
    pixels: Zeroizing<Vec<u8>>,
    opaque: bool,
}

/// The bytes a canvas holds, its result included.
pub(crate) fn canvas_bytes(source: (u32, u32), scaled: (u32, u32)) -> u64 {
    let (from, to) = (u64::from(source.0), u64::from(scaled.0));
    let sums = (size_of::<[u32; 4]>() + size_of::<[u64; 4]>()) as u64;
    let pixel = PIXEL_BYTES as u64;
    from * pixel + to * sums + to * u64::from(scaled.1) * pixel
}

impl<'a> Canvas<'a> {
    /// `scaled` must not be larger than `source` on either side. Both are the sides as stored,
    /// before `orientation` applies.
    pub(crate) fn new(
        source: (u32, u32),
        scaled: (u32, u32),
        orientation: Orientation,
        colors: Option<ColorConversion>,
        budget: &'a Budget<'a>,
    ) -> Result<Canvas<'a>, ImageError> {
        debug_assert!(scaled.0 <= source.0 && scaled.1 <= source.1, "scales down");
        let width = scaled.0 as usize;
        Ok(Canvas {
            source,
            scaled,
            orientation,
            colors,
            budget,
            line: zeroed(source.0 as usize * PIXEL_BYTES)?,
            row_sums: Zeroizing::new(vec![[0; 4]; width]),
            sums: Zeroizing::new(vec![[0; 4]; width]),
            room: source.1,
            rows_out: 0,
            pixels: zeroed(width * scaled.1 as usize * PIXEL_BYTES)?,
            opaque: true,
        })
    }

    /// Takes the next source row, not premultiplied.
    ///
    /// # Errors
    ///
    /// Those of [`Budget::check`].
    pub(crate) fn row(&mut self, samples: &[u8], layout: Samples) -> Result<(), ImageError> {
        self.row_from(0, samples, layout)
    }

    /// Like [`row`](Self::row) with the first sample in column `left`. The rest of the row is
    /// transparent, and samples past its end are dropped.
    ///
    /// # Errors
    ///
    /// Those of [`Budget::check`].
    pub(crate) fn row_from(
        &mut self,
        left: u32,
        samples: &[u8],
        layout: Samples,
    ) -> Result<(), ImageError> {
        self.budget.check()?;
        let (line, _) = self.line.as_chunks_mut::<PIXEL_BYTES>();
        let start = (left as usize).min(line.len());
        let (before, line) = line.split_at_mut(start);
        before.fill([0; 4]);
        let written = write_rgba(samples, layout, line);
        line[written..].fill([0; 4]);
        if self.source == self.scaled {
            self.finish_row();
        } else {
            self.gather_row();
        }
        Ok(())
    }

    /// Adds the source row in `line` to the scaled rows it falls into.
    fn gather_row(&mut self) {
        self.row_sums.fill([0; 4]);
        gather_pixels(&self.line, self.source.0, &mut self.row_sums, self.scaled.0);
        let height = self.scaled.1;
        let first = height.min(self.room);
        add_weighted(&mut self.sums, &self.row_sums, first);
        self.room -= first;
        if self.room == 0 {
            self.take_mean();
            self.finish_row();
            self.sums.fill([0; 4]);
            self.room = self.source.1 - (height - first);
            add_weighted(&mut self.sums, &self.row_sums, height - first);
        }
    }

    /// Writes the mean of the gathered row to the start of `line`, not premultiplied.
    fn take_mean(&mut self) {
        let area = u64::from(self.source.0) * u64::from(self.source.1);
        let per_alpha = 1.0 / area as f32;
        let (line, _) = self.line.as_chunks_mut::<PIXEL_BYTES>();
        for (pixel, [red, green, blue, alpha]) in line.iter_mut().zip(self.sums.iter()) {
            let per_color = if *alpha == 0 {
                0.0
            } else {
                1.0 / *alpha as f32
            };
            *pixel = [
                rounded(*red as f32 * per_color),
                rounded(*green as f32 * per_color),
                rounded(*blue as f32 * per_color),
                rounded(*alpha as f32 * per_alpha),
            ];
        }
    }

    /// Converts the scaled row in `line` and writes it to its place in the result.
    fn finish_row(&mut self) {
        let row = &mut self.line[..self.scaled.0 as usize * PIXEL_BYTES];
        if let Some(colors) = &self.colors {
            colors.convert_row(row);
        }
        let (row, _) = row.as_chunks_mut::<PIXEL_BYTES>();
        for pixel in row.iter_mut() {
            let alpha = pixel[3];
            if alpha != u8::MAX {
                self.opaque = false;
                *pixel = premultiplied(*pixel);
            }
        }
        let (pixels, _) = self.pixels.as_chunks_mut::<PIXEL_BYTES>();
        let y = self.rows_out;
        self.rows_out += 1;
        if self.orientation == Orientation::UPRIGHT {
            let start = y as usize * row.len();
            if let Some(place) = pixels.get_mut(start..start + row.len()) {
                place.copy_from_slice(row);
            }
            return;
        }
        if y >= self.scaled.1 {
            return;
        }
        let (width, _) = self.orientation.turned_sides(self.scaled);
        for (x, pixel) in (0..).zip(row.iter()) {
            let (x, y) = self.orientation.upright_position((x, y), self.scaled);
            pixels[y as usize * width as usize + x as usize] = *pixel;
        }
    }

    /// The upright pixels, and whether all are opaque.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] when rows are missing.
    pub(crate) fn finish(self) -> Result<(Zeroizing<Vec<u8>>, bool), ImageError> {
        if self.rows_out != self.scaled.1 {
            return Err(ImageError::Malformed);
        }
        Ok((self.pixels, self.opaque))
    }
}

fn rounded(value: f32) -> u8 {
    (value + 0.5) as u8
}

fn premultiplied([red, green, blue, alpha]: [u8; 4]) -> [u8; 4] {
    let times_alpha = |level: u8| ((u32::from(level) * u32::from(alpha) + 127) / 255) as u8;
    [
        times_alpha(red),
        times_alpha(green),
        times_alpha(blue),
        alpha,
    ]
}

/// Writes `samples` to `line` as RGBA and returns the number of pixels written.
fn write_rgba(samples: &[u8], layout: Samples, line: &mut [[u8; 4]]) -> usize {
    fn each<const N: usize>(
        samples: &[u8],
        line: &mut [[u8; 4]],
        rgba: impl Fn(&[u8; N]) -> [u8; 4],
    ) -> usize {
        let (pixels, _) = samples.as_chunks::<N>();
        for (to, from) in line.iter_mut().zip(pixels) {
            *to = rgba(from);
        }
        pixels.len().min(line.len())
    }
    const OPAQUE: u8 = u8::MAX;
    match layout {
        Samples::Grey => each::<1>(samples, line, |&[grey]| [grey, grey, grey, OPAQUE]),
        Samples::GreyAlpha => each::<2>(samples, line, |&[grey, alpha]| [grey, grey, grey, alpha]),
        Samples::Rgb => each::<3>(samples, line, |&[red, green, blue]| {
            [red, green, blue, OPAQUE]
        }),
        Samples::Rgba => each::<4>(samples, line, |pixel| *pixel),
        Samples::RgbUnused => each::<4>(samples, line, |&[red, green, blue, _]| {
            [red, green, blue, OPAQUE]
        }),
    }
}

/// Adds each pixel of a row of `from` pixels to the one or two of `to` pixels it falls into. A sum
/// is at most 255 × 255 × `from`, which fits a `u32` for the widest source allowed.
fn gather_pixels(line: &[u8], from: u32, sums: &mut [[u32; 4]], to: u32) {
    let (pixels, _) = line.as_chunks::<PIXEL_BYTES>();
    let mut sums = sums.iter_mut();
    let Some(mut sum) = sums.next() else {
        return;
    };
    let mut room = from;
    for [red, green, blue, alpha] in pixels {
        let alpha = u32::from(*alpha);
        let parts = [
            u32::from(*red) * alpha,
            u32::from(*green) * alpha,
            u32::from(*blue) * alpha,
            alpha,
        ];
        let first = to.min(room);
        for (sum, part) in sum.iter_mut().zip(parts) {
            *sum += part * first;
        }
        room -= first;
        if room == 0 {
            let Some(next) = sums.next() else {
                return;
            };
            sum = next;
            let rest = to - first;
            for (sum, part) in sum.iter_mut().zip(parts) {
                *sum += part * rest;
            }
            room = from - rest;
        }
    }
}

fn add_weighted(sums: &mut [[u64; 4]], parts: &[[u32; 4]], weight: u32) {
    if weight == 0 {
        return;
    }
    let weight = u64::from(weight);
    for (sum, part) in sums.iter_mut().zip(parts) {
        for (sum, part) in sum.iter_mut().zip(part) {
            *sum += u64::from(*part) * weight;
        }
    }
}
