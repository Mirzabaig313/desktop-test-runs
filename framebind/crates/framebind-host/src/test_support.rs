//! The fixture font of this crate's tests, and a picture format with its decoder.

use framebind_core::image::{DecodeAsk, DecodedImage, ImageDecoder, ImageError, ImageHeader};
use framebind_core::plugin::CancelToken;
use framebind_text::{Font, FontCollection};
use zeroize::Zeroizing;

const FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

pub fn font() -> Font {
    Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses")
}

/// The fixture font as the one font of a collection.
pub(crate) fn fonts() -> FontCollection {
    FontCollection::single(font())
}

/// The side of the test picture, in px.
const SIDE_PX: u32 = 8;

/// A decoder of the tests' own format: the width and height as two little-endian `u32`s, then
/// the RGBA bytes.
pub(crate) struct TinyDecoder;

impl ImageDecoder for TinyDecoder {
    fn header(&self, encoded: &[u8], _cancel: &CancelToken) -> Result<ImageHeader, ImageError> {
        let side = |at: usize| -> Result<u32, ImageError> {
            let bytes = encoded.get(at..at + 4).ok_or(ImageError::Malformed)?;
            Ok(u32::from_le_bytes(bytes.try_into().expect("four bytes")))
        };
        ImageHeader::new(side(0)?, side(4)?)
    }

    fn decode(
        &self,
        encoded: &[u8],
        _ask: DecodeAsk,
        cancel: &CancelToken,
    ) -> Result<DecodedImage, ImageError> {
        let header = self.header(encoded, cancel)?;
        let pixels = Zeroizing::new(encoded[8..].to_vec());
        DecodedImage::new(header.width_px(), header.height_px(), true, pixels)
    }
}

/// The test picture in [`TinyDecoder`]'s format.
pub(crate) fn encoded() -> Zeroizing<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&SIDE_PX.to_le_bytes());
    bytes.extend_from_slice(&SIDE_PX.to_le_bytes());
    bytes.resize(8 + (SIDE_PX * SIDE_PX * 4) as usize, 200);
    Zeroizing::new(bytes)
}
