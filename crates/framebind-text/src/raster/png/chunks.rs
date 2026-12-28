//! A PNG file's chunks (PNG specification, 5.3 and 5.6). Each length and CRC-32 is checked before
//! the data is used.

use super::{Checksums, PngError};

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

#[derive(Clone, Copy)]
pub(super) struct Chunk<'a> {
    pub kind: [u8; 4],
    pub data: &'a [u8],
}

/// The chunks of a file from a byte offset on.
pub(super) struct Chunks<'a> {
    png: &'a [u8],
    at: usize,
    checksums: Checksums,
}

impl<'a> Chunks<'a> {
    pub(super) fn new(png: &'a [u8], at: usize, checksums: Checksums) -> Self {
        Self { png, at, checksums }
    }

    pub(super) fn at(&self) -> usize {
        self.at
    }

    /// [`PngError::Chunk`] when the chunk runs past the file, [`PngError::Crc`] when its CRC
    /// differs.
    pub(super) fn next_chunk(&mut self) -> Result<Chunk<'a>, PngError> {
        let head = self
            .png
            .get(self.at..)
            .and_then(|rest| rest.first_chunk::<8>());
        let Some(head) = head else {
            return Err(PngError::Chunk);
        };
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let start = self.at + 8;
        // This also refuses a length over the specification's 2^31 - 1, since the file is at most
        // `MAX_STRIKE_PNG_BYTES`.
        let fits = |end: &usize| {
            self.png
                .len()
                .checked_sub(4)
                .is_some_and(|last| *end <= last)
        };
        let Some(end) = start.checked_add(len).filter(fits) else {
            return Err(PngError::Chunk);
        };
        let (typed, crc) = (&self.png[self.at + 4..end], &self.png[end..end + 4]);
        if self.checksums == Checksums::Verify
            && crc32(typed) != u32::from_be_bytes([crc[0], crc[1], crc[2], crc[3]])
        {
            return Err(PngError::Crc);
        }
        self.at = end + 4;
        Ok(Chunk {
            kind: [head[4], head[5], head[6], head[7]],
            data: &typed[4..],
        })
    }
}

pub(super) struct Layout<'a> {
    pub header: &'a [u8],
    pub palette: Option<&'a [u8]>,
    pub transparency: Option<&'a [u8]>,
    /// Where the first image data chunk starts. The others follow it directly.
    pub data_at: usize,
}

/// Checks every chunk up to the end chunk: the header first, at most one palette and one
/// transparency chunk before the image data, and the image data in one sequence. Unknown critical
/// chunks are refused and ancillary ones skipped. Bytes after the end chunk are not read.
pub(super) fn layout(png: &[u8], checksums: Checksums) -> Result<Layout<'_>, PngError> {
    if png.get(..8) != Some(&SIGNATURE[..]) {
        return Err(PngError::NotPng);
    }
    let mut chunks = Chunks::new(png, 8, checksums);
    let first = chunks.next_chunk()?;
    if &first.kind != b"IHDR" {
        return Err(PngError::NotPng);
    }
    let mut found = Layout {
        header: first.data,
        palette: None,
        transparency: None,
        data_at: 0,
    };
    // 0 before the image data, 1 in it, 2 after it.
    let mut data = 0;
    loop {
        let at = chunks.at();
        let chunk = chunks.next_chunk()?;
        let in_data = &chunk.kind == b"IDAT";
        match (&chunk.kind, data) {
            (b"IEND", 1 | 2) => return Ok(found),
            (b"IDAT", 0) => found.data_at = at,
            (b"IDAT", 1) => {}
            (b"PLTE", 0) if found.palette.is_none() && found.transparency.is_none() => {
                found.palette = Some(chunk.data);
            }
            (b"tRNS", 0) if found.transparency.is_none() => found.transparency = Some(chunk.data),
            (kind, _) if is_ancillary(kind) && !matches!(kind, b"tRNS") => {}
            _ => return Err(PngError::Chunk),
        }
        data = match (data, in_data) {
            (0, true) => 1,
            (1, false) => 2,
            (state, _) => state,
        };
    }
}

/// The first letter of an ancillary chunk's type is lower case.
fn is_ancillary(kind: &[u8; 4]) -> bool {
    kind[0].is_ascii_lowercase()
}

/// The data of consecutive `IDAT` chunks. [`layout`] has checked them, so a chunk that does not
/// read ends them.
pub(super) struct ImageData<'a> {
    chunks: Chunks<'a>,
    done: bool,
}

impl<'a> ImageData<'a> {
    pub(super) fn new(png: &'a [u8], at: usize) -> Self {
        Self {
            chunks: Chunks::new(png, at, Checksums::Skip),
            done: false,
        }
    }

    pub(super) fn next_part(&mut self) -> Option<&'a [u8]> {
        if self.done {
            return None;
        }
        match self.chunks.next_chunk() {
            Ok(chunk) if &chunk.kind == b"IDAT" => Some(chunk.data),
            _ => {
                self.done = true;
                None
            }
        }
    }
}

/// CRC-32 tables for 16 bytes a step ("slicing by 16"). Table `k` holds the CRC of a byte followed
/// by `k` zero bytes. The polynomial is 0xEDB88320, reflected.
const CRC_TABLES: [[u32; 256]; 16] = crc_tables();

const fn crc_tables() -> [[u32; 256]; 16] {
    let mut tables = [[0u32; 256]; 16];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        tables[0][n] = c;
        n += 1;
    }
    let mut t = 1;
    while t < 16 {
        let mut n = 0;
        while n < 256 {
            let previous = tables[t - 1][n];
            tables[t][n] = (previous >> 8) ^ tables[0][(previous & 0xFF) as usize];
            n += 1;
        }
        t += 1;
    }
    tables
}

/// The CRC-32 of the PNG specification, annex D.
fn crc32(bytes: &[u8]) -> u32 {
    let t = &CRC_TABLES;
    let mut c = !0u32;
    let (steps, rest) = bytes.as_chunks::<16>();
    for w in steps {
        let low = c ^ u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        c = t[15][(low & 0xFF) as usize]
            ^ t[14][((low >> 8) & 0xFF) as usize]
            ^ t[13][((low >> 16) & 0xFF) as usize]
            ^ t[12][(low >> 24) as usize];
        for (k, &byte) in w[4..].iter().enumerate() {
            c ^= t[11 - k][usize::from(byte)];
        }
    }
    for &b in rest {
        c = t[0][((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}
