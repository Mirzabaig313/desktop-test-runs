//! Core-local fakes of the image ports, for this crate's unit tests, which cannot use
//! `framebind-test` (guideline 22 of `AGENTS.md`).

use zeroize::Zeroizing;

use super::{
    AssetPath, AssetReader, DecodeAsk, DecodedImage, FilePath, FileReader, ImageDecoder,
    ImageError, ImageHeader,
};
use crate::plugin::CancelToken;

/// `Err(Cancelled)` once `cancel` is cancelled: the check each fake makes before its work.
fn check(cancel: &CancelToken) -> Result<(), ImageError> {
    if cancel.is_cancelled() {
        return Err(ImageError::Cancelled);
    }
    Ok(())
}

/// Decodes any non-empty bytes as one solid grey picture of the sides it was made with,
/// scaled down to fit the ask. A cancelled token answers `Cancelled` before any work.
pub(crate) struct FakeDecoder {
    header: ImageHeader,
    opaque: bool,
}

impl FakeDecoder {
    pub(crate) fn new(header: ImageHeader, opaque: bool) -> FakeDecoder {
        FakeDecoder { header, opaque }
    }
}

impl ImageDecoder for FakeDecoder {
    fn header(&self, encoded: &[u8], cancel: &CancelToken) -> Result<ImageHeader, ImageError> {
        check(cancel)?;
        if encoded.is_empty() {
            return Err(ImageError::Malformed);
        }
        Ok(self.header)
    }

    fn decode(
        &self,
        encoded: &[u8],
        ask: DecodeAsk,
        cancel: &CancelToken,
    ) -> Result<DecodedImage, ImageError> {
        let header = self.header(encoded, cancel)?;
        let width_px = header.width_px().min(ask.max_width_px());
        let height_px = header.height_px().min(ask.max_height_px());
        let len = width_px as usize * height_px as usize * 4;
        let alpha = if self.opaque { 255 } else { 128 };
        let mut pixels = Zeroizing::new(vec![alpha; len]);
        let (rows, _) = pixels.as_chunks_mut::<4>();
        for pixel in rows {
            pixel[..3].fill(alpha / 2);
        }
        DecodedImage::new(width_px, height_px, self.opaque, pixels)
    }
}

/// One stored file, read through both the asset port and the file port, with the cap. A
/// cancelled token answers `Cancelled` before the read.
pub(crate) struct FakeReader {
    bytes: Zeroizing<Vec<u8>>,
}

impl FakeReader {
    pub(crate) fn new(bytes: &[u8]) -> FakeReader {
        FakeReader {
            bytes: Zeroizing::new(bytes.to_vec()),
        }
    }

    fn read_capped(
        &self,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        check(cancel)?;
        if self.bytes.len() > max_bytes {
            return Err(ImageError::TooLarge);
        }
        Ok(Zeroizing::new(self.bytes.to_vec()))
    }
}

impl AssetReader for FakeReader {
    fn read(
        &self,
        _path: &AssetPath,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        self.read_capped(max_bytes, cancel)
    }
}

impl FileReader for FakeReader {
    fn read(
        &self,
        _path: &FilePath,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        self.read_capped(max_bytes, cancel)
    }
}
