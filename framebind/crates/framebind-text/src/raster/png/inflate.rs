//! The zlib stream of a PNG's image data (RFC 1950) and its DEFLATE blocks (RFC 1951): stored,
//! fixed Huffman and dynamic Huffman blocks, written from the RFCs. The output is the image's
//! rows, whose size the header fixes: the inflater writes into a buffer of exactly that size
//! and stops at the first byte past it, so a stream that would inflate further does no more
//! work than the image needs. Within a block each step reads input or writes output; a block
//! can cost ten bits of input and make its codes anew, so the count of blocks is bounded too
//! (`MAX_STRIKE_DEFLATE_BLOCKS` and one more per `EXTRA_BLOCK_EVERY_BYTES` of rows). The work is bounded by the input, the output and that count.

use std::sync::OnceLock;

use super::chunks::ImageData;

use super::huffman::{
    CODE_LENGTH_TABLE, DISTANCE_TABLE, END, Entry, Gaps, Huffman, KIND, LITERAL, LITERAL_TABLE,
    MATCH, MAX_SYMBOLS, Meaning, PAIR, UNUSED, entry, extra, value,
};
use super::{Checksums, PngError};

/// The inflated bytes: a buffer of the image's exact size, filled from its start.
pub(super) struct Output<'a> {
    bytes: &'a mut [u8],
    written: usize,
    /// The farthest a match may reach back: the window the zlib header names.
    window: usize,
}

impl<'a> Output<'a> {
    pub(super) fn new(bytes: &'a mut [u8]) -> Self {
        Self {
            bytes,
            written: 0,
            window: 1 << 15,
        }
    }

    /// Writes `byte`; [`PngError::Long`] when the buffer is full.
    fn byte(&mut self, byte: u8) -> Result<(), PngError> {
        let slot = self.bytes.get_mut(self.written).ok_or(PngError::Long)?;
        *slot = byte;
        self.written += 1;
        Ok(())
    }

    /// Writes `bytes`; [`PngError::Long`], and nothing written, when they do not fit.
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), PngError> {
        let end = self.written + bytes.len();
        let slots = self
            .bytes
            .get_mut(self.written..end)
            .ok_or(PngError::Long)?;
        slots.copy_from_slice(bytes);
        self.written = end;
        Ok(())
    }

    /// Writes `len` bytes copied from `distance` back ([`copy_match`]).
    fn copy(&mut self, distance: usize, len: usize) -> Result<(), PngError> {
        copy_match(self.bytes, self.written, distance, len, self.window)?;
        self.written += len;
        Ok(())
    }

    fn is_full(&self) -> bool {
        self.written == self.bytes.len()
    }
}

/// The bytes from `at` to `end` copied from `distance` back, for a short match: 8 bytes at a
/// time when the distance is at least 8, else 4 at a time when it is at least 4, and else a
/// byte at a time. A piece never reads a byte at or past the one it writes first, so each reads
/// only bytes already written, as the byte-at-a-time copy does. The last piece may write up to
/// 7 bytes past `end`, when the buffer has room for them; those bytes are written again before
/// they are output (the inflater fills the buffer in order, and a stream that stops short of filling it is
/// refused).
#[inline(always)]
fn copy_short(bytes: &mut [u8], mut at: usize, distance: usize, end: usize) {
    let piece = if distance >= 8 {
        8
    } else if distance >= 4 {
        4
    } else {
        1
    };
    if piece == 1 || end + 8 > bytes.len() {
        for i in at..end {
            bytes[i] = bytes[i - distance];
        }
        return;
    }
    while at < end {
        let from = at - distance;
        if piece == 8 {
            bytes.copy_within(from..from + 8, at);
        } else {
            bytes.copy_within(from..from + 4, at);
        }
        at += piece;
    }
}

/// Writes `len` bytes into `bytes` at `written`, copied from `distance` back:
/// [`PngError::Deflate`] when that is before the start or past `window`, [`PngError::Long`] when
/// they do not fit. A short match is copied in pieces of 8, 4 or 1 bytes ([`copy_short`]; a call
/// to copy a few bytes costs more). A longer one that repeats bytes it writes itself (longer than its distance) is copied
/// in pieces that double, since from `from` on the output repeats every `distance` bytes and each
/// piece can be all of it written so far.
#[inline(always)]
fn copy_match(
    bytes: &mut [u8],
    written: usize,
    distance: usize,
    len: usize,
    window: usize,
) -> Result<(), PngError> {
    let from = match written.checked_sub(distance) {
        Some(from) if distance <= window => from,
        _ => return Err(PngError::Deflate),
    };
    let end = written + len;
    if end > bytes.len() {
        return Err(PngError::Long);
    }
    if len <= 32 {
        copy_short(bytes, written, distance, end);
    } else if distance >= len {
        bytes.copy_within(from..from + len, written);
    } else {
        let mut at = written;
        while at < end {
            let piece = (end - at).min(at - from);
            bytes.copy_within(from..from + piece, at);
            at += piece;
        }
    }
    Ok(())
}

/// The bits of the image data, read from the lowest bit of each byte up, across its chunks.
pub(super) struct Bits<'a> {
    data: ImageData<'a>,
    part: &'a [u8],
    held: u64,
    count: u32,
}

impl<'a> Bits<'a> {
    fn new(data: ImageData<'a>) -> Self {
        Self {
            data,
            part: &[],
            held: 0,
            count: 0,
        }
    }

    /// The next byte of the data, across chunks.
    fn next_byte(&mut self) -> Option<u8> {
        loop {
            if let Some((&byte, rest)) = self.part.split_first() {
                self.part = rest;
                return Some(byte);
            }
            self.part = self.data.next_part()?;
        }
    }

    /// Holds at least 56 bits, or every bit left: whole bytes, 8 at a time while a chunk has
    /// them.
    #[inline]
    fn refill(&mut self) {
        if let Some(word) = self.part.first_chunk::<8>() {
            let bytes = (63 - self.count) / 8;
            let fresh = u64::from_le_bytes(*word) & ((1u64 << (bytes * 8)) - 1);
            self.held |= fresh << self.count;
            self.count += bytes * 8;
            self.part = &self.part[bytes as usize..];
            return;
        }
        while self.count <= 56 {
            let Some(byte) = self.next_byte() else {
                return;
            };
            self.held |= u64::from(byte) << self.count;
            self.count += 8;
        }
    }

    /// The next `n` bits (at most 32) without reading them, zeros past the end of the data.
    #[inline]
    pub(super) fn peek(&mut self, n: u32) -> u32 {
        if self.count < n {
            self.refill();
        }
        (self.held & ((1u64 << n) - 1)) as u32
    }

    /// Reads `n` bits (at most 32) that were peeked; [`PngError::Truncated`] past the end.
    #[inline]
    pub(super) fn skip(&mut self, n: u32) -> Result<(), PngError> {
        if self.count < n {
            self.refill();
            if self.count < n {
                return Err(PngError::Truncated);
            }
        }
        self.held >>= n;
        self.count -= n;
        Ok(())
    }

    /// The next `n` bits (at most 32), the first read lowest.
    #[inline]
    pub(super) fn take(&mut self, n: u32) -> Result<u32, PngError> {
        let value = self.peek(n);
        self.skip(n)?;
        Ok(value)
    }

    /// Drops the bits up to the next byte boundary.
    fn align(&mut self) {
        let partial = self.count % 8;
        self.held >>= partial;
        self.count -= partial;
    }

    /// Appends the next `len` bytes, after [`Bits::align`], to `out`: those held, then straight
    /// from the chunks. [`PngError::Long`] when they do not fit, [`PngError::Truncated`] past the
    /// end of the data.
    fn copy_bytes(&mut self, mut len: usize, out: &mut Output<'_>) -> Result<(), PngError> {
        while len > 0 && self.count >= 8 {
            out.byte(self.take(8)? as u8)?;
            len -= 1;
        }
        while len > 0 {
            if self.part.is_empty() {
                self.part = self.data.next_part().ok_or(PngError::Truncated)?;
                continue;
            }
            let (now, rest) = self.part.split_at(len.min(self.part.len()));
            out.bytes(now)?;
            self.part = rest;
            len -= now.len();
        }
        Ok(())
    }
}

/// Inflates the zlib stream of `data` into `out`, which must end exactly full, in at most
/// `blocks` blocks: a block can cost ten bits of input and make its codes anew, so the count
/// bounds that work. The header must name DEFLATE with a window of at most 32 KiB and no preset
/// dictionary, and no match reaches past the window it names; with [`Checksums::Verify`] its
/// check bits and the Adler-32 of the output are checked too.
pub(super) fn inflate(
    data: ImageData<'_>,
    out: &mut Output<'_>,
    blocks: usize,
    checksums: Checksums,
) -> Result<(), PngError> {
    let mut bits = Bits::new(data);
    // A dynamic block's codes, made again in place for each such block.
    let mut lit = Literals::empty(Meaning::Literal);
    let mut dist = Distances::empty(Meaning::Distance);
    let (cmf, flg) = (bits.take(8)?, bits.take(8)?);
    let check_fails = checksums == Checksums::Verify && (cmf * 256 + flg) % 31 != 0;
    if cmf & 0x0F != 8 || cmf >> 4 > 7 || flg & 0x20 != 0 || check_fails {
        return Err(PngError::Deflate);
    }
    // The window the header names, 2^(CINFO + 8) bytes: as zlib, no match reaches further.
    out.window = 1 << ((cmf >> 4) + 8);
    for block in 1.. {
        if block > blocks {
            return Err(PngError::TooManyBlocks);
        }
        let last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => stored(&mut bits, out)?,
            1 => {
                let (lit, dist) = fixed_codes()?;
                codes(&mut bits, out, lit, dist)?;
            }
            2 => {
                dynamic_codes(&mut bits, &mut lit, &mut dist)?;
                codes(&mut bits, out, &lit, &dist)?;
            }
            _ => return Err(PngError::Deflate),
        }
        if last {
            break;
        }
    }
    if !out.is_full() {
        return Err(PngError::Short);
    }
    bits.align();
    let mut adler = 0u32;
    for _ in 0..4 {
        adler = (adler << 8) | bits.take(8)?;
    }
    let stored = || adler32(out.bytes);
    if checksums == Checksums::Verify && adler != super::stage(super::Stage::Adler, stored) {
        return Err(PngError::Adler);
    }
    Ok(())
}

/// A stored block: its length and the length's complement, then that many bytes.
fn stored(bits: &mut Bits<'_>, out: &mut Output<'_>) -> Result<(), PngError> {
    bits.align();
    let len = bits.take(16)?;
    if bits.take(16)? != !len & 0xFFFF {
        return Err(PngError::Deflate);
    }
    bits.copy_bytes(len as usize, out)
}

/// The first length of each length symbol 257 to 285, and its extra bits.
const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
/// The first distance of each distance symbol 0 to 29, and its extra bits.
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// What a literal and length symbol means: a byte (0 to 255), the end of the block (256), a
/// length with its base and extra bits (257 to 285), nothing (286 and 287).
#[inline]
pub(super) fn literal_meaning(symbol: u16) -> Entry {
    let at = usize::from(symbol.wrapping_sub(257));
    match symbol {
        0..=255 => entry(LITERAL, 0, u32::from(symbol)),
        256 => entry(END, 0, 0),
        _ => match (LENGTH_BASE.get(at), LENGTH_EXTRA.get(at)) {
            (Some(&base), Some(&extra)) => entry(MATCH, u32::from(extra), u32::from(base)),
            _ => entry(UNUSED, 0, 0),
        },
    }
}

/// What a distance symbol means: a distance with its base and extra bits (0 to 29), nothing (30
/// and 31).
#[inline]
pub(super) fn distance_meaning(symbol: u16) -> Entry {
    let at = usize::from(symbol);
    match (DISTANCE_BASE.get(at), DISTANCE_EXTRA.get(at)) {
        (Some(&base), Some(&extra)) => entry(MATCH, u32::from(extra), u32::from(base)),
        _ => entry(UNUSED, 0, 0),
    }
}

/// The literal and length code, and the distance code, with their lookup tables' sizes.
type Literals = Huffman<LITERAL_TABLE>;
type Distances = Huffman<DISTANCE_TABLE>;

/// The longest match DEFLATE has.
const MAX_MATCH: usize = 258;

/// A block's symbols, read with `lit` and `dist` until its end: literal bytes, and matches
/// copied from the output written so far. Most are read by [`codes_fast`]; near the end of the
/// data or of the image, one at a time with every read checked.
fn codes(
    bits: &mut Bits<'_>,
    out: &mut Output<'_>,
    lit: &Literals,
    dist: &Distances,
) -> Result<(), PngError> {
    loop {
        if codes_fast(bits, out, lit, dist)? {
            return Ok(());
        }
        let symbol = lit.read(bits)?;
        match symbol & KIND {
            LITERAL => {
                out.byte(value(symbol) as u8)?;
                if symbol & PAIR != 0 {
                    out.byte((symbol >> 24) as u8)?;
                }
            }
            MATCH => {
                let len = value(symbol) + bits.take(extra(symbol))?;
                let distance = dist.read(bits)?;
                if distance & KIND != MATCH {
                    return Err(PngError::Deflate);
                }
                let distance = value(distance) + bits.take(extra(distance))?;
                out.copy(distance as usize, len as usize)?;
            }
            END => return Ok(()),
            _ => return Err(PngError::Deflate),
        }
    }
}

/// Symbols while the current chunk holds 8 more bytes and the output has room for the longest
/// match after two pairs of literals, zlib's `inflate_fast`: each refill gives 56 bits, enough
/// for three codes, or for a length's extra bits and a distance's code and extra bits
/// (5 + 15 + 13), so the reads between are not checked; 16 bytes in the chunk cover the loop's
/// two refills. The bit reader's state and the
/// output's position are kept in locals for the loop and written back after it, so they stay in
/// registers. `true` at the end of the block, `false` when the checked reads must go on.
fn codes_fast<'a>(
    bits: &mut Bits<'a>,
    out: &mut Output<'_>,
    lit: &Literals,
    dist: &Distances,
) -> Result<bool, PngError> {
    let mut fast = Fast {
        part: bits.part,
        held: bits.held,
        count: bits.count,
    };
    let mut written = out.written;
    let result = loop {
        // Room for two pairs of literals and the longest match after them.
        if fast.part.len() < 16 || out.bytes.len() - written <= MAX_MATCH + 4 {
            break Ok(false);
        }
        fast.refill();
        let mut symbol = match fast.code(lit, bits) {
            Ok(symbol) => symbol,
            Err(error) => break Err(error),
        };
        // Up to three codes from one refill (at most 45 bits): literals while they come.
        let mut codes_read = 1;
        let mut failed = None;
        while symbol & KIND == LITERAL && codes_read < 3 {
            written += put_literals(out.bytes, written, symbol);
            match fast.code(lit, bits) {
                Ok(next) => symbol = next,
                Err(error) => {
                    failed = Some(error);
                    break;
                }
            }
            codes_read += 1;
        }
        if let Some(error) = failed {
            break Err(error);
        }
        fast.refill();
        match symbol & KIND {
            LITERAL => written += put_literals(out.bytes, written, symbol),
            MATCH => {
                let len = (value(symbol) + fast.take(extra(symbol))) as usize;
                let distance = match fast.code(dist, bits) {
                    Ok(distance) if distance & KIND == MATCH => distance,
                    Ok(_) => break Err(PngError::Deflate),
                    Err(error) => break Err(error),
                };
                let distance = (value(distance) + fast.take(extra(distance))) as usize;
                if let Err(error) = copy_match(out.bytes, written, distance, len, out.window) {
                    break Err(error);
                }
                written += len;
            }
            END => break Ok(true),
            _ => break Err(PngError::Deflate),
        }
    };
    (bits.part, bits.held, bits.count) = (fast.part, fast.held, fast.count);
    out.written = written;
    result
}

/// Writes the literal of `entry` at `at` in `bytes`, and the second of a [`PAIR`] after it: how
/// many it wrote. [`codes_fast`] leaves room for both.
#[inline(always)]
fn put_literals(bytes: &mut [u8], at: usize, entry: Entry) -> usize {
    bytes[at] = value(entry) as u8;
    if entry & PAIR == 0 {
        return 1;
    }
    bytes[at + 1] = (entry >> 24) as u8;
    2
}

/// The bit reader's state while [`codes_fast`] runs.
struct Fast<'a> {
    part: &'a [u8],
    held: u64,
    count: u32,
}

impl<'a> Fast<'a> {
    /// Tops the bits held up to at least 56 from the next 8 bytes of the chunk, without a
    /// branch: the bits it puts above the count are the stream's next bits, which the next
    /// refill puts there again, so holding them changes nothing.
    #[inline(always)]
    fn refill(&mut self) {
        let Some(word) = self.part.first_chunk::<8>() else {
            return;
        };
        let bytes = (63 - self.count) / 8;
        self.held |= u64::from_le_bytes(*word) << self.count;
        self.count += bytes * 8;
        self.part = &self.part[bytes as usize..];
    }

    /// Reads `n` bits of those held, which the loop knows are there.
    #[inline(always)]
    fn take(&mut self, n: u32) -> u32 {
        debug_assert!(n <= self.count, "a read past the bits held");
        let value = (self.held & ((1u64 << n) - 1)) as u32;
        self.held >>= n;
        self.count -= n;
        value
    }

    /// The next code's [`Entry`]: by `code`'s table, else, rarely, by its checked read through
    /// `bits`, with the state handed over and taken back.
    #[inline(always)]
    fn code<const N: usize>(
        &mut self,
        code: &Huffman<N>,
        bits: &mut Bits<'a>,
    ) -> Result<Entry, PngError> {
        let entry = code.lookup(self.held);
        if entry != 0 {
            // The entry's low 6 bits are its code's length (bits 4 and 5 are 0).
            self.held = self.held.wrapping_shr(entry);
            self.count -= entry & 15;
            return Ok(entry);
        }
        (bits.part, bits.held, bits.count) = (self.part, self.held, self.count);
        let entry = code.read(bits);
        (self.part, self.held, self.count) = (bits.part, bits.held, bits.count);
        entry
    }
}

/// The fixed codes (RFC 1951, 3.2.6): literals and lengths of 8, 9, 7 and 8 bits, and 30
/// distance codes of 5 bits (32 lengths, as the RFC gives them). Made once for the process.
fn fixed_codes() -> Result<&'static (Literals, Distances), PngError> {
    static FIXED: OnceLock<Option<(Literals, Distances)>> = OnceLock::new();
    let made = FIXED.get_or_init(|| {
        let mut lit = [8u8; MAX_SYMBOLS];
        lit[144..256].fill(9);
        lit[256..280].fill(7);
        let lit = Huffman::new(&lit, Gaps::OneBitCode, Meaning::Literal).ok()?;
        let dist = Huffman::new(&[5; 32], Gaps::OneBitCode, Meaning::Distance).ok()?;
        Some((lit, dist))
    });
    made.as_ref().ok_or(PngError::Deflate)
}

/// The order the code length code's lengths are sent in (RFC 1951, 3.2.7).
const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// A dynamic block's header: the counts, the code length code, then the literal, length and
/// distance code lengths, run-length coded. Refused as zlib refuses them: more than 286
/// literal and length codes or 30 distance codes, a repeat with nothing before it, runs past
/// the counts, a code with no end of block, and codes over-subscribed or incomplete.
fn dynamic_codes(
    bits: &mut Bits<'_>,
    lit: &mut Literals,
    dist: &mut Distances,
) -> Result<(), PngError> {
    let literals = bits.take(5)? as usize + 257;
    let distances = bits.take(5)? as usize + 1;
    let code_lengths = bits.take(4)? as usize + 4;
    if literals > 286 || distances > 30 {
        return Err(PngError::Deflate);
    }
    let mut cl = [0u8; 19];
    for &symbol in &CODE_LENGTH_ORDER[..code_lengths] {
        cl[symbol] = bits.take(3)? as u8;
    }
    let cl = Huffman::<CODE_LENGTH_TABLE>::new(&cl, Gaps::None, Meaning::Plain)?;
    let total = literals + distances;
    let mut lengths = [0u8; 286 + 30];
    let mut at = 0;
    while at < total {
        let symbol = value(cl.read(bits)?);
        let (length, repeat) = match symbol {
            0..=15 => (symbol as u8, 1),
            16 => {
                let previous = at.checked_sub(1).map(|p| lengths[p]);
                (previous.ok_or(PngError::Deflate)?, 3 + bits.take(2)?)
            }
            17 => (0, 3 + bits.take(3)?),
            _ => (0, 11 + bits.take(7)?),
        };
        let end = at + repeat as usize;
        let run = lengths.get_mut(at..end).filter(|_| end <= total);
        run.ok_or(PngError::Deflate)?.fill(length);
        at = end;
    }
    // The end of block, symbol 256, needs a code.
    if lengths[256] == 0 {
        return Err(PngError::Deflate);
    }
    lit.build(&lengths[..literals], Gaps::OneBitCode)?;
    dist.build(&lengths[literals..total], Gaps::OneBitCode)
}

/// The Adler-32 of `bytes` (RFC 1950, 8.2), 8 bytes at a time in plain 64-bit sums (no vector
/// unit needed, so every compiler keeps them in registers). Within each block of 5,552 bytes
/// (the most whose sums stay in 32 bits before they are reduced), `sums[k]` holds two lanes of
/// 32 bits, the bytes at places `k` and `k + 4` of each 8-byte word, and `before[k]` what they
/// held before each word. Runs of [`ADLER_RUN`] words add up in lanes of 16 bits first (the
/// even and the odd places), half the work a word, and are widened into those lanes at the
/// run's end. At the block's end they give the same `a` and `b` as the byte-by-byte sums: `a`
/// gains every byte, and `b` gains 8 times `a` for each word, 8 times the bytes of all earlier
/// words, and each byte weighted 8 down to 1 by its place.
pub(super) fn adler32(bytes: &[u8]) -> u32 {
    const MODULUS: u64 = 65_521;
    let (mut a, mut b) = (1u64, 0u64);
    for block in bytes.chunks(5552) {
        let (words, rest) = block.as_chunks::<8>();
        let (mut sums, mut before) = ([0u64; 4], [0u64; 4]);
        for run in words.chunks(ADLER_RUN) {
            add_run(run, &mut sums, &mut before);
        }
        let (sum, earlier, weighted) = lane_totals(sums, before);
        b += words.len() as u64 * 8 * a + 8 * earlier + weighted;
        a += sum;
        for &byte in rest {
            a += u64::from(byte);
            b += a;
        }
        a %= MODULUS;
        b %= MODULUS;
    }
    ((b << 16) | a) as u32
}

/// The words of one run of [`adler32`]: at most 16, so that its sums in lanes of 16 bits stay
/// under 2^16 (a place's sum is at most 16 * 255, and what it held before each word at most
/// 255 * (0 + 1 + ... + 15) = 30,600).
const ADLER_RUN: usize = 16;

/// Adds one run of at most [`ADLER_RUN`] words to [`adler32`]'s lanes: each of the run's words
/// in 16-bit lanes (the even places in `even`, the odd in `odd`), then the run's totals widened
/// into `sums` and `before`, where each word of the run also held all of `sums` before it.
#[inline(always)]
fn add_run(run: &[[u8; 8]], sums: &mut [u64; 4], before: &mut [u64; 4]) {
    /// The low byte of each 16-bit lane.
    const BYTES: u64 = 0x00FF_00FF_00FF_00FF;
    /// The low half of each 32-bit lane.
    const HALVES: u64 = 0x0000_FFFF_0000_FFFF;
    let (mut even, mut odd, mut even_before, mut odd_before) = (0u64, 0u64, 0u64, 0u64);
    for word in run {
        let x = u64::from_le_bytes(*word);
        even_before += even;
        odd_before += odd;
        even += x & BYTES;
        odd += (x >> 8) & BYTES;
    }
    // Places 0 and 4, 1 and 5, 2 and 6, 3 and 7, as `sums` holds them.
    let widen = |even: u64, odd: u64| {
        [
            even & HALVES,
            odd & HALVES,
            (even >> 16) & HALVES,
            (odd >> 16) & HALVES,
        ]
    };
    let (run_sums, run_before) = (widen(even, odd), widen(even_before, odd_before));
    let words = run.len() as u64;
    for k in 0..4 {
        before[k] += words * sums[k] + run_before[k];
        sums[k] += run_sums[k];
    }
}

/// The totals of [`adler32`]'s lanes: the bytes, what the lanes held before each word, and the
/// bytes weighted 8 down to 1 by their place in the word (lane `k` of `sums[k]` is place `k`,
/// its high lane place `k + 4`).
fn lane_totals(sums: [u64; 4], before: [u64; 4]) -> (u64, u64, u64) {
    let (mut sum, mut earlier, mut weighted) = (0, 0, 0);
    for k in 0..4 {
        let (low, high) = (sums[k] & 0xFFFF_FFFF, sums[k] >> 32);
        sum += low + high;
        earlier += (before[k] & 0xFFFF_FFFF) + (before[k] >> 32);
        weighted += (8 - k as u64) * low + (4 - k as u64) * high;
    }
    (sum, earlier, weighted)
}
