//! Works out how much memory `image-webp` needs for the code tables of a lossless picture.
//!
//! A picture of any size may bring up to 65,536 groups of five prefix codes, and the package makes
//! a table for each: a file of a few MB can ask for more than 1 GB. Only the data says how many
//! there are, so this module reads it up to the pixels and adds up what the package allocates on
//! the way.
//!
//! The bits must be read exactly as `image-webp` 0.2.5 reads them. It departs from the format for a
//! code of two symbols (its pull request 228 fixes that). A file where this matters is read both
//! ways, and the larger count is used.
//!
//! Before updating `image-webp`: check its `lossless/decoder/` for changes, above all the table
//! sizes in `huffman.rs`. Then run this module's tests and `tests/memory/`, and measure
//! `src/tests/time.rs` again.
//!
//! The format:
//! <https://developers.google.com/speed/webp/docs/webp_lossless_bitstream_specification>.

use framebind_core::image::ImageError;

use crate::budget::Budget;

/// The green code with the largest colour cache.
const MAX_SYMBOLS: usize = 280 + (1 << 11);
const MAX_CODE_BITS: usize = 15;
/// Longer codes go through a second table in the package.
const FIRST_TABLE_BITS: usize = 10;
/// Five codes of 56 bytes, in a list that grows by doubling.
const GROUP_BYTES: u64 = 3 * 5 * 56;

/// Alphabet sizes: green with the lengths, then red, blue, alpha and distances.
const GREEN_SYMBOLS: usize = 256 + 24;
const OTHER_SYMBOLS: [usize; 4] = [256, 256, 256, 40];

const SYMBOLS_PER_CHECK: u32 = 4_096;

/// The order in which the lengths of the length code are stored.
const LENGTH_ORDER: [usize; 19] = [
    17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
];

/// How a code of two 1-bit symbols is read. The two ways differ unless the smaller symbol comes
/// first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TwoSymbols {
    /// As `image-webp` 0.2.5 does it: bit 0 is the symbol written first, and two equal symbols
    /// still take a bit.
    AsWritten,
    /// As the format says: bit 0 is the smaller symbol, and two equal symbols take no bit.
    InOrder,
}

/// What the package keeps for a picture of `sides`. `stream` starts at the transforms. Each part is
/// added to `fixed` and reserved as it is found.
///
/// # Errors
///
/// [`ImageError::Malformed`] when the data cannot be read, and those of [`Budget::reserve`].
pub(crate) fn package_bytes(
    stream: &[u8],
    sides: (u32, u32),
    fixed: u64,
    budget: &Budget,
) -> Result<u64, ImageError> {
    let mut reader = TableReader::new(stream, TwoSymbols::AsWritten, fixed, budget);
    let written = reader.count(sides);
    if !reader.bits.in_doubt || !matches!(written, Ok(_) | Err(ImageError::Malformed)) {
        return written;
    }
    let ordered = TableReader::new(stream, TwoSymbols::InOrder, fixed, budget).count(sides);
    match (written, ordered) {
        (Ok(written), Ok(ordered)) => Ok(written.max(ordered)),
        // The package refuses the file or reads it the other way.
        (Ok(bytes), Err(ImageError::Malformed)) => Ok(bytes),
        (_, ordered) => ordered,
    }
}

/// A side in blocks of `1 << bits` pixels.
fn blocks(side: u32, bits: u32) -> u32 {
    side.div_ceil(1 << bits)
}

fn area((width, height): (u32, u32)) -> u64 {
    u64::from(width) * u64::from(height)
}

/// The symbols a colour cache adds to the green code.
fn cache_symbols(bits: Option<u32>) -> usize {
    bits.map_or(0, |bits| 1 << bits)
}

pub(crate) struct TableReader<'a> {
    bits: Bits<'a>,
    kept: u64,
    fixed: u64,
    budget: &'a Budget<'a>,
    /// Since the last budget check.
    symbols: u32,
}

impl<'a> TableReader<'a> {
    pub(crate) fn new(
        stream: &'a [u8],
        two_symbols: TwoSymbols,
        fixed: u64,
        budget: &'a Budget<'a>,
    ) -> TableReader<'a> {
        TableReader {
            bits: Bits {
                bytes: stream,
                at: 0,
                two_symbols,
                in_doubt: false,
            },
            kept: 0,
            fixed,
            budget,
            symbols: 0,
        }
    }

    /// Reads up to the pixels and returns the bytes the package keeps.
    pub(crate) fn count(&mut self, (width, height): (u32, u32)) -> Result<u64, ImageError> {
        let width = self.read_transforms(width, height)?;
        let cache_bits = self.bits.read_cache_bits()?;
        let mut groups = 1;
        if self.bits.read(1)? == 1 {
            let block_bits = self.bits.read(3)? + 2;
            let blocks = (blocks(width, block_bits), blocks(height, block_bits));
            // Four bytes a block to decode it, and two for the group's number.
            self.keep(area(blocks) * 6)?;
            groups = u32::from(self.read_small_picture(area(blocks))?) + 1;
        }
        if let Some(bits) = cache_bits {
            self.keep(4 << bits)?;
        }
        for _ in 0..groups {
            self.keep(GROUP_BYTES)?;
            let green = GREEN_SYMBOLS + cache_symbols(cache_bits);
            for symbols in [green].into_iter().chain(OTHER_SYMBOLS) {
                let code = self.read_code(symbols)?;
                self.keep(code.table_bytes())?;
            }
        }
        Ok(self.kept)
    }

    fn keep(&mut self, bytes: u64) -> Result<(), ImageError> {
        self.budget.reserve(self.fixed + self.kept + bytes)?;
        self.kept += bytes;
        Ok(())
    }

    fn count_symbol(&mut self) -> Result<(), ImageError> {
        self.symbols += 1;
        if self.symbols == SYMBOLS_PER_CHECK {
            self.symbols = 0;
            self.budget.check()?;
        }
        Ok(())
    }

    /// Returns the width of the picture that the transforms leave.
    fn read_transforms(&mut self, width: u32, height: u32) -> Result<u32, ImageError> {
        let mut width = width;
        let mut seen = [false; 4];
        while self.bits.read(1)? == 1 {
            let kind = self.bits.read(2)?;
            if std::mem::replace(&mut seen[kind as usize], true) {
                return Err(ImageError::Malformed);
            }
            match kind {
                // A predictor or colour factor for each block, stored as a picture.
                0 | 1 => {
                    let block_bits = self.bits.read(3)? + 2;
                    let blocks = (blocks(width, block_bits), blocks(height, block_bits));
                    self.keep(area(blocks) * 4)?;
                    self.read_small_picture(area(blocks))?;
                }
                // Subtract green: no data.
                2 => {}
                // A palette, stored as a picture of one row. A small one packs several pixels into
                // one.
                _ => {
                    let colors = self.bits.read(8)? + 1;
                    self.keep(u64::from(colors) * 4)?;
                    self.read_small_picture(colors.into())?;
                    width = match colors {
                        0..=2 => blocks(width, 3),
                        3..=4 => blocks(width, 2),
                        5..=16 => blocks(width, 1),
                        _ => width,
                    };
                }
            }
        }
        Ok(width)
    }

    /// Reads a picture of `count` pixels with one group of codes. Returns the largest number that
    /// red and green make in it.
    ///
    /// Only literal pixels matter: copies and cache hits repeat an earlier pixel or give 0, so no
    /// pixel is kept. A copy from before the start is not caught here, but the package refuses it.
    fn read_small_picture(&mut self, count: u64) -> Result<u16, ImageError> {
        let cache_bits = self.bits.read_cache_bits()?;
        let green = self.read_code(GREEN_SYMBOLS + cache_symbols(cache_bits))?;
        let [red, blue, alpha, distance] = OTHER_SYMBOLS.map(|symbols| self.read_code(symbols));
        let (red, blue, alpha, distance) = (red?, blue?, alpha?, distance?);
        let mut left = count;
        let mut largest = 0;
        while left > 0 {
            self.count_symbol()?;
            let symbol = green.symbol(&mut self.bits)?;
            let mut pixels = 1;
            if symbol < 256 {
                let red = red.symbol(&mut self.bits)?;
                blue.symbol(&mut self.bits)?;
                alpha.symbol(&mut self.bits)?;
                largest = largest.max((red << 8) | symbol);
            } else if usize::from(symbol) < GREEN_SYMBOLS {
                pixels = self.bits.read_length(symbol - 256)?;
                let place = distance.symbol(&mut self.bits)?;
                self.bits.read_length(place)?;
            }
            left = left.checked_sub(pixels).ok_or(ImageError::Malformed)?;
        }
        Ok(largest)
    }

    fn read_code(&mut self, symbols: usize) -> Result<Code, ImageError> {
        self.count_symbol()?;
        Code::read(&mut self.bits, symbols)
    }
}

/// Reads bits from the lowest of each byte.
struct Bits<'a> {
    bytes: &'a [u8],
    /// The index of the next bit.
    at: usize,
    two_symbols: TwoSymbols,
    /// Whether a code was met that [`TwoSymbols`] reads differently.
    in_doubt: bool,
}

impl Bits<'_> {
    /// At most 24 bits.
    fn read(&mut self, count: u32) -> Result<u32, ImageError> {
        debug_assert!(count <= 24, "a number of up to 24 bits");
        let end = self.at + count as usize;
        if end > self.bytes.len() * 8 {
            return Err(ImageError::Malformed);
        }
        let mut word = [0; 4];
        for (byte, from) in word.iter_mut().zip(&self.bytes[self.at / 8..]) {
            *byte = *from;
        }
        let bits = u32::from_le_bytes(word) >> (self.at % 8);
        self.at = end;
        Ok(bits & ((1 << count) - 1))
    }

    /// The size of the colour cache in bits, if there is one.
    fn read_cache_bits(&mut self) -> Result<Option<u32>, ImageError> {
        if self.read(1)? == 0 {
            return Ok(None);
        }
        match self.read(4)? {
            bits @ 1..=11 => Ok(Some(bits)),
            _ => Err(ImageError::Malformed),
        }
    }

    /// The length or distance that a prefix symbol starts.
    fn read_length(&mut self, symbol: u16) -> Result<u64, ImageError> {
        let symbol = u32::from(symbol);
        if symbol < 4 {
            return Ok(u64::from(symbol) + 1);
        }
        let extra = (symbol - 2) >> 1;
        let start = (2 + (symbol & 1)) << extra;
        Ok(u64::from(start + self.read(extra)?) + 1)
    }
}

/// A canonical prefix code: how many symbols have each length, and the symbols in code order.
struct Code {
    counts: [u16; MAX_CODE_BITS + 1],
    symbols: Vec<u16>,
}

impl Code {
    /// A single symbol takes no bits.
    fn single(symbol: u16) -> Code {
        Code {
            counts: [0; MAX_CODE_BITS + 1],
            symbols: vec![symbol],
        }
    }

    /// `symbols` is the size of the alphabet.
    fn read(bits: &mut Bits<'_>, symbols: usize) -> Result<Code, ImageError> {
        if bits.read(1)? == 1 {
            let has_two = bits.read(1)? == 1;
            let first_bits = if bits.read(1)? == 1 { 8 } else { 1 };
            let first = bits.read(first_bits)?;
            let second = if has_two { Some(bits.read(8)?) } else { None };
            let is_symbol = |symbol: u32| (symbol as usize) < symbols;
            if !is_symbol(first) || !second.is_none_or(is_symbol) {
                return Err(ImageError::Malformed);
            }
            let Some(second) = second else {
                return Ok(Code::single(first as u16));
            };
            bits.in_doubt |= first >= second;
            let (first, second) = match bits.two_symbols {
                TwoSymbols::InOrder if first == second => return Ok(Code::single(first as u16)),
                TwoSymbols::InOrder => (first.min(second), first.max(second)),
                TwoSymbols::AsWritten => (first, second),
            };
            let mut counts = [0; MAX_CODE_BITS + 1];
            counts[1] = 2;
            return Ok(Code {
                counts,
                symbols: vec![first as u16, second as u16],
            });
        }
        let mut of_lengths = [0; LENGTH_ORDER.len()];
        let count = 4 + bits.read(4)? as usize;
        for &place in &LENGTH_ORDER[..count] {
            of_lengths[place] = bits.read(3)? as u8;
        }
        let lengths = Code::from_lengths(&of_lengths)?;
        let mut all = [0; MAX_SYMBOLS];
        let all = &mut all[..symbols];
        read_lengths(bits, &lengths, all)?;
        Code::from_lengths(all)
    }

    /// A symbol of length 0 is not in the code.
    fn from_lengths(lengths: &[u8]) -> Result<Code, ImageError> {
        let mut counts = [0; MAX_CODE_BITS + 1];
        for &length in lengths {
            counts[usize::from(length)] += 1;
        }
        counts[0] = 0;
        // Where the symbols of each length start.
        let mut places = [0; MAX_CODE_BITS + 1];
        for length in 1..MAX_CODE_BITS {
            places[length + 1] = places[length] + usize::from(counts[length]);
        }
        let mut symbols = vec![0; counts.iter().map(|&count| usize::from(count)).sum()];
        for (symbol, &length) in (0..).zip(lengths) {
            if length > 0 {
                let place = &mut places[usize::from(length)];
                symbols[*place] = symbol;
                *place += 1;
            }
        }
        if let [symbol] = symbols[..] {
            return Ok(Code::single(symbol));
        }
        // The code must be complete and unambiguous.
        let longest = longest(&counts);
        let used: u32 = (1..=longest)
            .map(|length| u32::from(counts[length]) << (longest - length))
            .sum();
        if longest == 0 || used != 1 << longest {
            return Err(ImageError::Malformed);
        }
        Ok(Code { counts, symbols })
    }

    fn symbol(&self, bits: &mut Bits<'_>) -> Result<u16, ImageError> {
        if let [symbol] = self.symbols[..] {
            return Ok(symbol);
        }
        let (mut code, mut first, mut before) = (0, 0, 0);
        for &count in &self.counts[1..] {
            let count = u32::from(count);
            code |= bits.read(1)?;
            if code < first + count {
                let place = before + (code - first);
                return self
                    .symbols
                    .get(place as usize)
                    .copied()
                    .ok_or(ImageError::Malformed);
            }
            before += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(ImageError::Malformed)
    }

    /// An upper bound of the package's tables for this code, 2 bytes an entry. The first table is
    /// indexed by the first bits. Each prefix of longer codes adds a second table sized for the
    /// longest of them, in a vector that grows by doubling.
    fn table_bytes(&self) -> u64 {
        let longest = longest(&self.counts);
        if longest == 0 {
            return 0;
        }
        let first_bits = longest.min(FIRST_TABLE_BITS);
        let short: u64 = (1..=first_bits)
            .map(|length| u64::from(self.counts[length]) << (first_bits - length))
            .sum();
        let long = (1 << first_bits) - short;
        (2 << first_bits) + (long << (longest - first_bits)) * 2 * 3
    }
}

fn longest(counts: &[u16; MAX_CODE_BITS + 1]) -> usize {
    counts.iter().rposition(|&count| count > 0).unwrap_or(0)
}

/// Reads the code length of each symbol of an alphabet. The lengths are themselves coded with
/// `code`.
fn read_lengths(bits: &mut Bits<'_>, code: &Code, lengths: &mut [u8]) -> Result<(), ImageError> {
    let mut left = lengths.len();
    if bits.read(1)? == 1 {
        let count_bits = 2 + 2 * bits.read(3)?;
        let count = bits.read(count_bits)? as usize + 2;
        if count > lengths.len() {
            return Err(ImageError::Malformed);
        }
        left = count;
    }
    let mut previous = 8;
    let mut at = 0;
    while at < lengths.len() && left > 0 {
        left -= 1;
        let (length, times) = match code.symbol(bits)? {
            length @ 0..=15 => (length as u8, 1),
            16 => (previous, 3 + bits.read(2)?),
            17 => (0, 3 + bits.read(3)?),
            _ => (0, 11 + bits.read(7)?),
        };
        if length != 0 {
            previous = length;
        }
        let place = lengths.get_mut(at..at + times as usize);
        place.ok_or(ImageError::Malformed)?.fill(length);
        at += times as usize;
    }
    Ok(())
}
