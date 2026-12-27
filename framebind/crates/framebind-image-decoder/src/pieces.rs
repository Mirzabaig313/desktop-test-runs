//! A reader over pieces of a file as if they were one file, for the packages that read through
//! `std::io`. It copies nothing, and it is where a decode in such a package ends: each read asks
//! the budget now and then, and fails once the decode has to stop.

use std::io::{self, BufRead, ErrorKind, Read, Seek, SeekFrom};

use crate::budget::Budget;

/// The most bytes handed over at a time. A package works through what it was handed before it
/// reads again, so this bounds its work between two checks: 16 KiB of deflate blocks that bring
/// codes and no data, the slowest kind there is, take it one or two ms.
pub(crate) const MAX_READ_BYTES: usize = 16 * 1024;

/// How many reads go by between two checks, and how many bytes. A lossless WebP reads once for each
/// pixel, so a check each time would cost more than the read. A package that is done with one part
/// of the file and seeks the next is checked at once.
const READS_PER_CHECK: u32 = 256;
const BYTES_PER_CHECK: usize = 64 * 1024;

/// The error of a read that ends the decode. It carries no message.
pub(crate) fn stopped() -> io::Error {
    ErrorKind::Other.into()
}

/// The pieces, read in order.
pub(crate) struct Pieces<'a> {
    pieces: &'a [&'a [u8]],
    /// The piece read from now, or the count of the pieces at the end.
    piece: usize,
    /// The bytes of that piece already read.
    at: usize,
    budget: &'a Budget<'a>,
    /// The reads and the bytes since the last check.
    reads: u32,
    bytes: usize,
}

impl<'a> Pieces<'a> {
    pub(crate) fn new(pieces: &'a [&'a [u8]], budget: &'a Budget<'a>) -> Pieces<'a> {
        Pieces {
            pieces,
            piece: 0,
            at: 0,
            budget,
            reads: 0,
            bytes: 0,
        }
    }

    fn count_read(&mut self) -> io::Result<()> {
        self.reads += 1;
        if self.reads >= READS_PER_CHECK || self.bytes >= BYTES_PER_CHECK {
            self.check()?;
        }
        Ok(())
    }

    fn check(&mut self) -> io::Result<()> {
        (self.reads, self.bytes) = (0, 0);
        self.budget.check().map_err(|_| stopped())
    }

    /// How far into the whole the reader stands.
    fn position(&self) -> u64 {
        let before: usize = self.pieces[..self.piece].iter().map(|p| p.len()).sum();
        (before + self.at) as u64
    }

    fn len(&self) -> u64 {
        self.pieces.iter().map(|p| p.len() as u64).sum()
    }
}

impl BufRead for Pieces<'_> {
    #[inline]
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.count_read()?;
        let pieces = self.pieces;
        while let Some(piece) = pieces.get(self.piece) {
            let rest = &piece[self.at..];
            if !rest.is_empty() {
                return Ok(&rest[..rest.len().min(MAX_READ_BYTES)]);
            }
            self.piece += 1;
            self.at = 0;
        }
        Ok(&[])
    }

    #[inline]
    fn consume(&mut self, amount: usize) {
        self.at += amount;
        self.bytes += amount;
    }
}

impl Read for Pieces<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let ready = self.fill_buf()?;
        let amount = ready.len().min(out.len());
        out[..amount].copy_from_slice(&ready[..amount]);
        self.consume(amount);
        Ok(amount)
    }
}

impl Seek for Pieces<'_> {
    /// A place past the end reads as the end, as in a file.
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.check()?;
        let to = match to {
            SeekFrom::Start(to) => Some(to),
            SeekFrom::Current(by) => self.position().checked_add_signed(by),
            SeekFrom::End(by) => self.len().checked_add_signed(by),
        };
        let to = to.ok_or(ErrorKind::InvalidInput)?;
        let mut left = to;
        self.piece = 0;
        self.at = 0;
        for piece in self.pieces {
            if left < piece.len() as u64 {
                self.at = left as usize;
                break;
            }
            left -= piece.len() as u64;
            self.piece += 1;
        }
        Ok(to)
    }
}
