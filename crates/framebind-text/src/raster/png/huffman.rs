//! The canonical Huffman codes of DEFLATE (RFC 1951, 3.2.2), built from code lengths and read from
//! the bit stream. The tables hold what a symbol means, so the inflater looks nothing up per
//! symbol.

use std::hint::select_unpredictable;

use super::PngError;
use super::inflate::Bits;

const MAX_CODE_BITS: usize = 15;

/// Symbols of the literal and length code, the largest.
pub(super) const MAX_SYMBOLS: usize = 288;

/// Lookup table size of the literal and length code. Longer codes go through [`Huffman::long`].
pub(super) const LITERAL_TABLE: usize = 1 << 10;

/// Lookup table size of the distance code. Distances are rarer than literals, and a smaller table
/// is quicker to build.
pub(super) const DISTANCE_TABLE: usize = 1 << 8;

/// Lookup table size of the code length code, whose codes are at most 7 bits.
pub(super) const CODE_LENGTH_TABLE: usize = 1 << 7;

/// What a symbol means:
///
/// - bits 0 to 3: the length of its code, in the lookup table only
/// - bits 4 and 5: always 0, so the entry itself can be the count of a `u64` shift
/// - bits 8 to 11: the count of extra bits
/// - bits 12 and 13: the kind
/// - bits 16 to 31: the value (a literal byte, the base length or distance, or the symbol)
pub(super) type Entry = u32;

/// Set in a literal's lookup entry when a second literal follows in the same bits. Its byte is in
/// bits 24 to 31, the low bits hold the length of both codes, and bits 8 to 11 that of the first.
pub(super) const PAIR: Entry = 1 << 14;

/// The kinds of [`Entry`]. A code length symbol is a [`LITERAL`] too.
pub(super) const LITERAL: Entry = 0;
pub(super) const MATCH: Entry = 1 << 12;
pub(super) const END: Entry = 2 << 12;
pub(super) const UNUSED: Entry = 3 << 12;
pub(super) const KIND: Entry = 3 << 12;

pub(super) const fn entry(kind: Entry, extra: u32, value: u32) -> Entry {
    kind | (extra << 8) | (value << 16)
}

#[inline]
pub(super) fn value(entry: Entry) -> u32 {
    entry >> 16
}

#[inline]
pub(super) fn extra(entry: Entry) -> u32 {
    (entry >> 8) & 15
}

/// What the symbols of a code mean. An enum, so that building a table makes no indirect calls.
#[derive(Clone, Copy)]
pub(super) enum Meaning {
    /// Literals, the end of a block and lengths (`super::inflate::literal_meaning`).
    Literal,
    /// Distances (`super::inflate::distance_meaning`).
    Distance,
    /// Code length symbols, which mean themselves.
    Plain,
}

impl Meaning {
    #[inline(always)]
    fn of(self, symbol: u16) -> Entry {
        match self {
            Meaning::Literal => super::inflate::literal_meaning(symbol),
            Meaning::Distance => super::inflate::distance_meaning(symbol),
            Meaning::Plain => entry(LITERAL, 0, u32::from(symbol)),
        }
    }
}

/// What a code may leave unassigned, besides having no code at all.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Gaps {
    /// Nothing, for the code length code of a dynamic block.
    None,
    /// A single code of one bit, zlib's rule for literal, length and distance codes.
    OneBitCode,
}

/// A canonical Huffman code with a lookup table of `N` entries, a power of 2.
pub(super) struct Huffman<const N: usize> {
    /// The [`Entry`] for each value of the next `log2(N)` bits, the first bit lowest. 0 when the
    /// code is longer or unassigned.
    fast: [Entry; N],
    meaning: Meaning,
    /// For each code length, the first value past its codes, as 15 bits with the stream's first bit
    /// highest. A code has the first length whose end is past its bits.
    ends: [u16; MAX_CODE_BITS + 1],
    /// For each code length, what to add to a code (wrapping) for its place in `symbols`.
    places: [u16; MAX_CODE_BITS + 1],
    /// In canonical order: by length, then by symbol.
    symbols: [u16; MAX_SYMBOLS],
}

impl<const N: usize> Huffman<N> {
    const FAST_BITS: u32 = N.trailing_zeros();

    pub(super) fn empty(meaning: Meaning) -> Self {
        Self {
            fast: [0; N],
            meaning,
            ends: [0; MAX_CODE_BITS + 1],
            places: [0; MAX_CODE_BITS + 1],
            symbols: [0; MAX_SYMBOLS],
        }
    }

    pub(super) fn new(lengths: &[u8], gaps: Gaps, meaning: Meaning) -> Result<Self, PngError> {
        let mut code = Self::empty(meaning);
        code.build(lengths, gaps)?;
        Ok(code)
    }

    /// Builds the code of `lengths` in place, one length per symbol and 0 for no code. Refuses an
    /// over-subscribed code, and an incomplete one unless `gaps` allows it. A code with no codes
    /// builds, but every read from it fails.
    pub(super) fn build(&mut self, lengths: &[u8], gaps: Gaps) -> Result<(), PngError> {
        let mut counts = [0u16; MAX_CODE_BITS + 1];
        for &len in lengths.iter().take(MAX_SYMBOLS) {
            let Some(count) = counts.get_mut(usize::from(len)) else {
                return Err(PngError::Deflate);
            };
            *count += 1;
        }
        counts[0] = 0;
        let mut left = 1i32;
        for &count in &counts[1..] {
            left = (left << 1) - i32::from(count);
            if left < 0 {
                return Err(PngError::Deflate);
            }
        }
        let longest = counts.iter().rposition(|&c| c > 0).unwrap_or(0);
        if left > 0 && longest > 0 && !(gaps == Gaps::OneBitCode && longest == 1) {
            return Err(PngError::Deflate);
        }
        self.fast.fill(0);
        self.sort_symbols(lengths, &counts);
        self.fill_fast(&counts);
        self.end_lengths(&counts);
        if matches!(self.meaning, Meaning::Literal) {
            self.pair_literals();
        }
        Ok(())
    }

    fn sort_symbols(&mut self, lengths: &[u8], counts: &[u16; MAX_CODE_BITS + 1]) {
        let mut next = [0usize; MAX_CODE_BITS + 1];
        for len in 1..MAX_CODE_BITS {
            next[len + 1] = next[len] + usize::from(counts[len]);
        }
        for (symbol, &len) in lengths.iter().enumerate().take(MAX_SYMBOLS) {
            if len == 0 {
                continue;
            }
            let slot = &mut next[usize::from(len)];
            if let Some(entry) = self.symbols.get_mut(*slot) {
                *entry = symbol as u16;
            }
            *slot += 1;
        }
    }

    /// Fills the lookup table. The stream sends a code's first bit lowest, so each code is reversed
    /// and stored at every value that ends in it.
    fn fill_fast(&mut self, counts: &[u16; MAX_CODE_BITS + 1]) {
        let mut code = 0usize;
        let mut index = 0;
        let lengths = counts.iter().enumerate();
        for (len, &count) in lengths.take(Self::FAST_BITS as usize + 1).skip(1) {
            for _ in 0..count {
                let reversed = code.reverse_bits() >> (usize::BITS as usize - len);
                let mut entry = self.meaning.of(self.symbols[index]) | len as Entry;
                if entry & KIND == LITERAL {
                    entry |= (len as Entry) << 8;
                }
                for slot in self.fast.iter_mut().skip(reversed).step_by(1 << len) {
                    *slot = entry;
                }
                code += 1;
                index += 1;
            }
            code <<= 1;
        }
    }

    /// Computes `ends` and `places` for [`Huffman::long`].
    fn end_lengths(&mut self, counts: &[u16; MAX_CODE_BITS + 1]) {
        let (mut code, mut index) = (0u16, 0u16);
        for len in 1..=MAX_CODE_BITS {
            self.places[len] = index.wrapping_sub(code);
            code += counts[len];
            index += counts[len];
            // At most 2^15, because `build` refuses an over-subscribed code.
            self.ends[len] = code << (MAX_CODE_BITS - len);
            code <<= 1;
        }
    }

    /// Adds the second literal to entries whose lookup bits hold two literal codes ([`PAIR`]). In
    /// place and in order: the second's entry is at a lower index, or the same one, and may be
    /// paired already, so its own length is read from bits 8 to 11.
    fn pair_literals(&mut self) {
        for index in 0..N {
            let first = self.fast[index];
            let second = self.fast[(index >> (first & 15)) & (N - 1)];
            let second_len = (second >> 8) & 15;
            // Without a branch, because the order of the entries is unpredictable.
            let pairs = ((first | second) & KIND == LITERAL)
                & (first != 0)
                & (second_len != 0)
                & ((first & 15) + second_len <= Self::FAST_BITS);
            let paired = (first + second_len) | PAIR | ((second << 8) & 0xFF00_0000);
            self.fast[index] = select_unpredictable(pairs, paired, first);
        }
    }

    /// The [`Entry`] of the code that the low bits of `next` start with, or 0. `next` holds 15
    /// bits, zeros past the end of the data.
    #[inline(always)]
    pub(super) fn lookup(&self, next: u64) -> Entry {
        let entry = self.fast[(next as usize) & (N - 1)];
        if entry != 0 { entry } else { self.long(next) }
    }

    /// [`Huffman::lookup`] for a code longer than `FAST_BITS`, or none.
    #[inline(always)]
    fn long(&self, next: u64) -> Entry {
        // The next 15 bits, the first highest.
        let bits = (next as u16).reverse_bits() >> 1;
        for len in Self::FAST_BITS as usize + 1..=MAX_CODE_BITS {
            if bits < self.ends[len] {
                let code = bits >> (MAX_CODE_BITS - len);
                let place = usize::from(code.wrapping_add(self.places[len]));
                let symbol = self.symbols.get(place);
                return symbol.map_or(0, |&symbol| self.meaning.of(symbol) | len as Entry);
            }
        }
        0
    }

    /// Reads the next code. [`PngError::Truncated`] when the stream ends inside it,
    /// [`PngError::Deflate`] for bits that are no code.
    #[inline]
    pub(super) fn read(&self, bits: &mut Bits<'_>) -> Result<Entry, PngError> {
        let entry = self.lookup(u64::from(bits.peek(MAX_CODE_BITS as u32)));
        if entry == 0 {
            return Err(PngError::Deflate);
        }
        // Bits past the end peek as zeros. A code that needs them is refused here.
        bits.skip(entry & 15)?;
        Ok(entry)
    }
}
