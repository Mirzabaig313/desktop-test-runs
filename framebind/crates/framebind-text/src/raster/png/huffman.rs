//! The canonical Huffman codes of DEFLATE (RFC 1951, 3.2.2): built from code lengths, checked
//! as zlib checks them, and read from the bit stream. A code reads as an [`Entry`]: what its
//! symbol means (a literal, a length or a distance with its base and extra bits, the end of a
//! block, a symbol DEFLATE does not use), worked out when the code is built, as zlib does, so the
//! inflater looks nothing up per symbol.

use super::PngError;
use super::inflate::Bits;

/// The longest code DEFLATE has.
const MAX_CODE_BITS: usize = 15;

/// The most symbols a code has: the literal and length code's 288.
pub(super) const MAX_SYMBOLS: usize = 288;

/// The lookup table of the literal and length code: codes up to 10 bits are read with one
/// lookup; longer ones bit by bit.
pub(super) const LITERAL_TABLE: usize = 1 << 10;

/// The lookup table of the distance code: up to 8 bits (distances are rarer than literals, and
/// a smaller table is quicker to make for each block).
pub(super) const DISTANCE_TABLE: usize = 1 << 8;

/// The lookup table of the code length code, whose codes are at most 7 bits: every code in one
/// lookup.
pub(super) const CODE_LENGTH_TABLE: usize = 1 << 7;

/// What a symbol means, with the length of its code in the low 4 bits (set in the lookup
/// table; 0 elsewhere) and bits 4 and 5 always 0, so the entry itself can be a shift's count
/// (a shift of a `u64` reads the low 6 bits): bits 8 to 11 the count of extra bits, bits 12 and
/// 13 the kind, bits 16 to 31 the value (a literal byte, the first length or distance of the
/// symbol, or the symbol itself).
pub(super) type Entry = u32;

/// In a literal's lookup entry: a second literal follows in the same bits, its byte in bits 24
/// to 31 (the first's in 16 to 23), the length in the low bits the two codes' together, and the
/// first code's own length in bits 8 to 11.
pub(super) const PAIR: Entry = 1 << 14;

/// The kinds of [`Entry`]: a literal byte (also a code length symbol, whose value is the
/// symbol), a length or a distance, the end of a block, and a symbol that means nothing.
pub(super) const LITERAL: Entry = 0;
pub(super) const MATCH: Entry = 1 << 12;
pub(super) const END: Entry = 2 << 12;
pub(super) const UNUSED: Entry = 3 << 12;
/// The bits of an [`Entry`] that hold its kind.
pub(super) const KIND: Entry = 3 << 12;

/// An [`Entry`] of `kind` with `extra` extra bits and `value`.
pub(super) const fn entry(kind: Entry, extra: u32, value: u32) -> Entry {
    kind | (extra << 8) | (value << 16)
}

/// The value of an [`Entry`].
#[inline]
pub(super) fn value(entry: Entry) -> u32 {
    entry >> 16
}

/// The count of extra bits of an [`Entry`].
#[inline]
pub(super) fn extra(entry: Entry) -> u32 {
    (entry >> 8) & 15
}

/// What the symbols of a code mean: matched in place, so building a table calls no function
/// through a pointer.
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
    /// Nothing: the code length code of a dynamic block.
    None,
    /// A single code of one bit (zlib's rule for literal, length and distance codes).
    OneBitCode,
}

/// A canonical Huffman code, read with a lookup table of `N` entries (a power of 2).
pub(super) struct Huffman<const N: usize> {
    /// For each value of the next `log2(N)` bits (the first bit lowest, as the stream gives
    /// them), the [`Entry`] of the code they start with, its length in the low 4 bits; 0 when the
    /// code is longer or unassigned.
    fast: [Entry; N],
    /// What each symbol means.
    meaning: Meaning,
    /// How many codes there are of each length.
    counts: [u16; MAX_CODE_BITS + 1],
    /// The symbols in the codes' canonical order: by length, then by symbol.
    symbols: [u16; MAX_SYMBOLS],
}

impl<const N: usize> Huffman<N> {
    /// The bits one lookup reads.
    const FAST_BITS: u32 = N.trailing_zeros();

    /// A code with no codes yet, its symbols meaning what `meaning` says: [`Huffman::build`]
    /// makes it.
    pub(super) fn empty(meaning: Meaning) -> Self {
        Self {
            fast: [0; N],
            meaning,
            counts: [0; MAX_CODE_BITS + 1],
            symbols: [0; MAX_SYMBOLS],
        }
    }

    /// The code of `lengths` ([`Huffman::build`]).
    pub(super) fn new(lengths: &[u8], gaps: Gaps, meaning: Meaning) -> Result<Self, PngError> {
        let mut code = Self::empty(meaning);
        code.build(lengths, gaps)?;
        Ok(code)
    }

    /// Makes the code of `lengths` (one per symbol, 0 for a symbol with no code, each at most
    /// 15) in place, the table of the code before cleared. An over-subscribed code is refused,
    /// and an incomplete one unless `gaps` allows it: one code of one bit. A code with no codes
    /// builds, and reading from it fails.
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
        self.counts = counts;
        self.sort_symbols(lengths);
        self.fill_fast();
        if matches!(self.meaning, Meaning::Literal) {
            self.pair_literals();
        }
        Ok(())
    }

    /// Puts the symbols with a code in canonical order.
    fn sort_symbols(&mut self, lengths: &[u8]) {
        let mut next = [0usize; MAX_CODE_BITS + 1];
        for len in 1..MAX_CODE_BITS {
            next[len + 1] = next[len] + usize::from(self.counts[len]);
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

    /// Fills the table of codes up to `FAST_BITS` long: each code, its bits reversed (the
    /// stream sends a code's first bit lowest), at every value whose low bits it is.
    fn fill_fast(&mut self) {
        let mut code = 0usize;
        let mut index = 0;
        for len in 1..=Self::FAST_BITS as usize {
            for _ in 0..self.counts[len] {
                let reversed = code.reverse_bits() >> (usize::BITS as usize - len);
                let entry = self.meaning.of(self.symbols[index]) | len as Entry;
                for slot in self.fast.iter_mut().skip(reversed).step_by(1 << len) {
                    *slot = entry;
                }
                code += 1;
                index += 1;
            }
            code <<= 1;
        }
    }

    /// Where two literal codes fit in one lookup together, gives the first's entry the second
    /// literal too ([`PAIR`]): the second code starts where the first ends, so its entry is the
    /// one of the lookup's bits past the first code, when it is short enough to lie wholly in
    /// them. Done in place, in the order of the lookup's bits: the second's entry is at a lower
    /// place, or this one, and may be paired already, so a paired entry keeps its first code's
    /// own length in bits 8 to 11 (unused by a literal).
    fn pair_literals(&mut self) {
        for index in 0..N {
            let first = self.fast[index];
            let len = first & 15;
            let second = self.fast[(index >> len) & (N - 1)];
            let second_len = if second & PAIR == 0 {
                second & 15
            } else {
                (second >> 8) & 15
            };
            let both = len + second_len;
            let literal = |entry: Entry| entry != 0 && entry & KIND == LITERAL;
            // Chosen without a branch: the table's entries come in no order a branch learns.
            let pairs = literal(first) & literal(second) & (both <= Self::FAST_BITS);
            let second_byte = value(second) & 0xFF;
            let paired = (first & !15) | PAIR | (len << 8) | (second_byte << 24) | both;
            self.fast[index] = if pairs { paired } else { first };
        }
    }

    /// The [`Entry`] of the code that `next`'s low bits start with, its length in the low 4
    /// bits, when it is at most `FAST_BITS` long; else 0, and [`Huffman::read`] reads it.
    #[inline]
    pub(super) fn lookup(&self, next: u64) -> Entry {
        self.fast[(next as usize) & (N - 1)]
    }

    /// The next code's [`Entry`]: [`PngError::Truncated`] when the stream ends inside a code,
    /// [`PngError::Deflate`] for bits that are no code.
    #[inline]
    pub(super) fn read(&self, bits: &mut Bits<'_>) -> Result<Entry, PngError> {
        let next = bits.peek(MAX_CODE_BITS as u32);
        let entry = self.fast[(next as usize) & (N - 1)];
        if entry == 0 {
            let meaning = self.meaning;
            return self.read_long(bits, next).map(|symbol| meaning.of(symbol));
        }
        bits.skip(entry & 15)?;
        Ok(entry)
    }

    /// A code longer than `FAST_BITS`, or none, from the next bits `next`: bit by bit, in
    /// canonical order (the codes of each length follow the codes of the length before,
    /// doubled). Bits past the end of the data peek as zeros, so the code's length is skipped
    /// only once it is found.
    #[cold]
    fn read_long(&self, bits: &mut Bits<'_>, next: u32) -> Result<u16, PngError> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for (len, &count) in self.counts.iter().enumerate().skip(1) {
            code |= ((next >> (len - 1)) & 1) as i32;
            let count = i32::from(count);
            if code - first < count {
                let at = (index + code - first) as usize;
                bits.skip(len as u32)?;
                return self.symbols.get(at).copied().ok_or(PngError::Deflate);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(PngError::Deflate)
    }
}
