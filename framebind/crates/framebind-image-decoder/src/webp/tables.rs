//! What the package holds for a lossless WebP picture beside its pixels, worked out before it
//! decodes a byte.
//!
//! A lossless picture may bring up to 65,536 groups of five prefix codes, whatever its sides are,
//! and `image-webp` 0.2.5 makes a table for every one of them: a file of a few MB can ask for more
//! than 1 GB. Nothing outside the data says how many there are. So this module reads the data as
//! far as the last code, up to the pixels, and adds up what the package makes on the way: the
//! transforms' own small pictures, the picture that says which group a block uses, the colour
//! cache, and the tables.
//!
//! It reads the bits exactly as the package does: a reading that disagreed would count another
//! file's tables. The package departs from the format in one place, the code of two symbols, and a
//! later version may not (its pull request 228 mends it). So a file in which the two readings
//! differ is read both ways ([`TwoSymbols`]), and the larger count holds for either.
//!
//! **Before `image-webp` moves** to another version: read what changed in its `lossless/decoder/`,
//! above all in `huffman.rs` (the size of a table) and in the reading of the codes; run
//! `tests/memory/` and the tests of this module, which hold this reading to the package's; and
//! measure the time of a lossy picture again (`src/tests/time.rs`).
//!
//! It keeps no pixel, and holds the five codes it reads at a time.
//!
//! The format:
//! <https://developers.google.com/speed/webp/docs/webp_lossless_bitstream_specification>.

use framebind_core::image::ImageError;

use crate::budget::Budget;

/// The most codes a colour cache of the largest size adds to the green code's 280.
const MAX_SYMBOLS: usize = 280 + (1 << 11);
const MAX_CODE_BITS: usize = 15;
/// The package looks a code up by its first bits, at most this many, and a longer code in a second
/// table.
const FIRST_TABLE_BITS: usize = 10;
/// The package's list of groups holds five codes of 56 bytes each, and grows by doubling.
const GROUP_BYTES: u64 = 3 * 5 * 56;

/// The symbols each code of a group has: green with the lengths, red, blue, alpha, distances.
const GREEN_SYMBOLS: usize = 256 + 24;
const OTHER_SYMBOLS: [usize; 4] = [256, 256, 256, 40];

/// How many symbols go by between two looks at the budget.
const SYMBOLS_PER_CHECK: u32 = 4_096;

/// The order in which the lengths of the code for lengths are written.
const LENGTH_ORDER: [usize; 19] = [
    17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
];

/// How a code of two symbols of 1 bit is read. The two ways differ when the symbol written first is
/// not the smaller one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TwoSymbols {
    /// The bit 0 stands for the symbol written first, and one written twice takes a bit too:
    /// `image-webp` 0.2.5.
    AsWritten,
    /// The bit 0 stands for the smaller symbol, and one written twice takes no bit: the format.
    InOrder,
}

/// What the package keeps for the picture whose data is `stream`, from its transforms on, with
/// these `sides`, however it reads a code of two symbols. Every part is added to `fixed` and asked
/// of the budget as it is found.
///
/// # Errors
///
/// [`ImageError::Malformed`] when the data cannot be read, and the budget's.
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

/// One reading of the data.
pub(crate) struct TableReader<'a> {
    bits: Bits<'a>,
    kept: u64,
    fixed: u64,
    budget: &'a Budget<'a>,
    /// The symbols read since the last look at the budget.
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

    /// Reads up to the pixels and answers what the package keeps for a picture of these sides.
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

    /// Reads the transforms and answers the width of the picture they apply to.
    fn read_transforms(&mut self, width: u32, height: u32) -> Result<u32, ImageError> {
        let mut width = width;
        let mut seen = [false; 4];
        while self.bits.read(1)? == 1 {
            let kind = self.bits.read(2)?;
            if std::mem::replace(&mut seen[kind as usize], true) {
                return Err(ImageError::Malformed);
            }
            match kind {
                // A predictor or a colour factor for each block, as a picture of its own.
                0 | 1 => {
                    let block_bits = self.bits.read(3)? + 2;
                    let blocks = (blocks(width, block_bits), blocks(height, block_bits));
                    self.keep(area(blocks) * 4)?;
                    self.read_small_picture(area(blocks))?;
                }
                // Green taken from red and blue: no data.
                2 => {}
                // A palette, as a picture of one row. A small one packs several pixels in one.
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

    /// Reads a picture of `count` pixels that has one group of codes, and answers the largest
    /// number that red and green make in it.
    ///
    /// That is the largest among the pixels written out. A run copied from before and a colour out
    /// of the cache repeat a pixel that is there already, or give the empty cache's 0, so where a
    /// run comes from and what the cache holds change nothing, and no pixel is kept. A run from
    /// before the start is no error here: the package refuses the file.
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

/// The data read bit by bit, the lowest bit of a byte first.
struct Bits<'a> {
    bytes: &'a [u8],
    /// The next bit.
    at: usize,
    two_symbols: TwoSymbols,
    /// Whether a code was met that the other way of reading two symbols reads otherwise.
    in_doubt: bool,
}

impl Bits<'_> {
    /// The next `count` bits as a number, at most 24 of them.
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

    /// Whether the picture has a colour cache, and the bits of its size.
    fn read_cache_bits(&mut self) -> Result<Option<u32>, ImageError> {
        if self.read(1)? == 0 {
            return Ok(None);
        }
        match self.read(4)? {
            bits @ 1..=11 => Ok(Some(bits)),
            _ => Err(ImageError::Malformed),
        }
    }

    /// The length or the distance that a symbol of the two alphabets starts.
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

/// A prefix code: how many symbols have each length, and the symbols in the order of their codes.
struct Code {
    counts: [u16; MAX_CODE_BITS + 1],
    symbols: Vec<u16>,
}

impl Code {
    /// A code of one symbol, which takes no bits.
    fn single(symbol: u16) -> Code {
        Code {
            counts: [0; MAX_CODE_BITS + 1],
            symbols: vec![symbol],
        }
    }

    /// Reads the code for an alphabet of `symbols`.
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

    /// The code in which each symbol has the length at its place, or none for 0.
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
        // Every string of bits has to stand for a symbol, and none for two.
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

    /// An upper bound of the package's tables for this code, 2 bytes an entry: one entry for each
    /// string of its first bits, and for each of those that starts longer codes a second table that
    /// takes the longest of them. That one grows by doubling.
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

/// The length of the longest code.
fn longest(counts: &[u16; MAX_CODE_BITS + 1]) -> usize {
    counts.iter().rposition(|&count| count > 0).unwrap_or(0)
}

/// Reads the length of each symbol of an alphabet, itself written in the code `code`.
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
