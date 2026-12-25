//! The canonical Huffman codes of DEFLATE (RFC 1951, 3.2.2): built from code lengths, checked
//! as zlib checks them, and read from the bit stream. A code reads as an [`Entry`]: what its
//! symbol means (a literal, a length or a distance with its base and extra bits, the end of a
//! block, a symbol DEFLATE does not use), worked out when the code is built, as zlib does, so the
//! inflater looks nothing up per symbol.

use std::hint::select_unpredictable;

use super::PngError;
use super::inflate::Bits;

/// The longest code DEFLATE has.
const MAX_CODE_BITS: usize = 15;

/// The most symbols a code has: the literal and length code's 288.
pub(super) const MAX_SYMBOLS: usize = 288;

/// The lookup table of the literal and length code: codes up to 10 bits are read with one
/// lookup; longer ones by their length first ([`Huffman::lookup`]).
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
    /// For each code length, where its codes end: the first value past them, of the next 15 bits
    /// with the stream's first bit highest. The codes of a length follow those of the length
    /// before, so a longer code is of the first length whose end is past its bits.
    ends: [u16; MAX_CODE_BITS + 1],
    /// For each code length, what to add to a code (wrapping) for its place in `symbols`.
    places: [u16; MAX_CODE_BITS + 1],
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
            ends: [0; MAX_CODE_BITS + 1],
            places: [0; MAX_CODE_BITS + 1],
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
        self.sort_symbols(lengths, &counts);
        self.fill_fast(&counts);
        self.end_lengths(&counts);
        if matches!(self.meaning, Meaning::Literal) {
            self.pair_literals();
        }
        Ok(())
    }

    /// Puts the symbols with a code in canonical order.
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

    /// Fills the table of codes up to `FAST_BITS` long: each code, its bits reversed (the
    /// stream sends a code's first bit lowest), at every value whose low bits it is.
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

    /// Works out `ends` and `places`, by which [`Huffman::long`] reads.
    fn end_lengths(&mut self, counts: &[u16; MAX_CODE_BITS + 1]) {
        let (mut code, mut index) = (0u16, 0u16);
        for len in 1..=MAX_CODE_BITS {
            self.places[len] = index.wrapping_sub(code);
            code += counts[len];
            index += counts[len];
            // At most 2^15: `build` refused a code with more codes than its lengths have room for.
            self.ends[len] = code << (MAX_CODE_BITS - len);
            code <<= 1;
        }
    }

    /// Where two literal codes fit in one lookup together, gives the first's entry the second
    /// literal too ([`PAIR`]): the second code starts where the first ends, so its entry is the
    /// one of the lookup's bits past the first code, when it is short enough to lie wholly in
    /// them. Done in place, in the order of the lookup's bits: the second's entry is at a lower
    /// place, or this one, and may be paired already, so its own length is read from bits 8 to 11.
    fn pair_literals(&mut self) {
        for index in 0..N {
            let first = self.fast[index];
            let second = self.fast[(index >> (first & 15)) & (N - 1)];
            let second_len = (second >> 8) & 15;
            // Chosen without a branch: the table's entries come in no order a branch learns.
            let pairs = ((first | second) & KIND == LITERAL)
                & (first != 0)
                & (second_len != 0)
                & ((first & 15) + second_len <= Self::FAST_BITS);
            let paired = (first + second_len) | PAIR | ((second << 8) & 0xFF00_0000);
            self.fast[index] = select_unpredictable(pairs, paired, first);
        }
    }

    /// The [`Entry`] of the code that `next`'s low bits start with, its length in the low 4
    /// bits; 0 when they start with no code. `next` holds 15 bits, zeros past the end of the
    /// data.
    #[inline(always)]
    pub(super) fn lookup(&self, next: u64) -> Entry {
        let entry = self.fast[(next as usize) & (N - 1)];
        if entry != 0 { entry } else { self.long(next) }
    }

    /// [`Huffman::lookup`] for a code longer than `FAST_BITS`, or none.
    #[inline(always)]
    fn long(&self, next: u64) -> Entry {
        // The next 15 bits, the first highest, as codes count.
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

    /// The next code's [`Entry`]: [`PngError::Truncated`] when the stream ends inside a code,
    /// [`PngError::Deflate`] for bits that are no code.
    #[inline]
    pub(super) fn read(&self, bits: &mut Bits<'_>) -> Result<Entry, PngError> {
        let entry = self.lookup(u64::from(bits.peek(MAX_CODE_BITS as u32)));
        if entry == 0 {
            return Err(PngError::Deflate);
        }
        // Bits past the end of the data peek as zeros: a code that needs them is refused here.
        bits.skip(entry & 15)?;
        Ok(entry)
    }
}
