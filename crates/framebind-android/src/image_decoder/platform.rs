//! [`AndroidDecoder`]: the image port over the NDK's `AImageDecoder`, available from API 30.

use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::{self, NonNull};

use framebind_core::image::{DecodeAsk, DecodedImage, ImageDecoder, ImageError, ImageHeader};
use framebind_core::plugin::CancelToken;

use super::{DecoderCalls, decode_picture, picture_header, plan};

const _: () = {
    assert!(plan::SUCCESS == ndk_sys::ANDROID_IMAGE_DECODER_SUCCESS);
    assert!(plan::INCOMPLETE == ndk_sys::ANDROID_IMAGE_DECODER_INCOMPLETE);
    assert!(plan::ERROR == ndk_sys::ANDROID_IMAGE_DECODER_ERROR);
    assert!(plan::INVALID_CONVERSION == ndk_sys::ANDROID_IMAGE_DECODER_INVALID_CONVERSION);
    assert!(plan::INVALID_SCALE == ndk_sys::ANDROID_IMAGE_DECODER_INVALID_SCALE);
    assert!(plan::BAD_PARAMETER == ndk_sys::ANDROID_IMAGE_DECODER_BAD_PARAMETER);
    assert!(plan::INVALID_INPUT == ndk_sys::ANDROID_IMAGE_DECODER_INVALID_INPUT);
    assert!(plan::SEEK_ERROR == ndk_sys::ANDROID_IMAGE_DECODER_SEEK_ERROR);
    assert!(plan::INTERNAL_ERROR == ndk_sys::ANDROID_IMAGE_DECODER_INTERNAL_ERROR);
    assert!(plan::UNSUPPORTED_FORMAT == ndk_sys::ANDROID_IMAGE_DECODER_UNSUPPORTED_FORMAT);
    assert!(plan::FINISHED == ndk_sys::ANDROID_IMAGE_DECODER_FINISHED);
    assert!(plan::INVALID_STATE == ndk_sys::ANDROID_IMAGE_DECODER_INVALID_STATE);
    assert!(plan::ALPHA_OPAQUE == ndk_sys::ANDROID_BITMAP_FLAGS_ALPHA_OPAQUE as i32);
};

/// Holds nothing: each call opens a platform decoder of its own.
pub(crate) struct AndroidDecoder;

impl ImageDecoder for AndroidDecoder {
    fn header(&self, encoded: &[u8], cancel: &CancelToken) -> Result<ImageHeader, ImageError> {
        picture_header(self, encoded, cancel)
    }

    fn decode(
        &self,
        encoded: &[u8],
        ask: DecodeAsk,
        cancel: &CancelToken,
    ) -> Result<DecodedImage, ImageError> {
        decode_picture(self, encoded, ask, cancel)
    }
}

/// A live `AImageDecoder`: only [`AndroidDecoder::delete`], which takes it by value, ends it. It
/// borrows the encoded bytes, which the decoder reads until then. The pointer makes it `!Send`, as
/// `imagedecoder.h` asks for one thread.
pub(super) struct Handle<'a> {
    decoder: NonNull<ndk_sys::AImageDecoder>,
    encoded: PhantomData<&'a [u8]>,
}

impl DecoderCalls for AndroidDecoder {
    type Handle<'a> = Handle<'a>;

    fn create<'a>(&self, encoded: &'a [u8]) -> Result<Handle<'a>, i32> {
        let mut decoder = ptr::null_mut();
        // SAFETY: the pointer and the length are one live slice's, which the handle borrows until
        // the decoder is deleted. `decoder` is a live out-parameter.
        let code = unsafe {
            ndk_sys::AImageDecoder_createFromBuffer(
                encoded.as_ptr().cast::<c_void>(),
                encoded.len(),
                &raw mut decoder,
            )
        };
        if code != plan::SUCCESS {
            return Err(code);
        }
        // The header promises a decoder on success.
        let decoder = NonNull::new(decoder).ok_or(plan::INTERNAL_ERROR)?;
        Ok(Handle {
            decoder,
            encoded: PhantomData,
        })
    }

    fn delete(&self, handle: Handle<'_>) {
        // SAFETY: the decoder is live (`Handle`), and taking the handle by value makes this its
        // last use.
        unsafe { ndk_sys::AImageDecoder_delete(handle.decoder.as_ptr()) };
    }

    fn sides(&self, handle: &Handle<'_>) -> (i32, i32) {
        // SAFETY: the decoder is live (`Handle`) and owns the header info for as long as it lives.
        unsafe {
            let info = ndk_sys::AImageDecoder_getHeaderInfo(handle.decoder.as_ptr());
            (
                ndk_sys::AImageDecoderHeaderInfo_getWidth(info),
                ndk_sys::AImageDecoderHeaderInfo_getHeight(info),
            )
        }
    }

    fn alpha_flags(&self, handle: &Handle<'_>) -> i32 {
        // SAFETY: as in `sides`.
        unsafe {
            let info = ndk_sys::AImageDecoder_getHeaderInfo(handle.decoder.as_ptr());
            ndk_sys::AImageDecoderHeaderInfo_getAlphaFlags(info)
        }
    }

    fn set_rgba_8888(&self, handle: &mut Handle<'_>) -> i32 {
        let format = ndk_sys::AndroidBitmapFormat::ANDROID_BITMAP_FORMAT_RGBA_8888.0 as i32;
        // SAFETY: the decoder is live (`Handle`) and borrowed mutably.
        unsafe { ndk_sys::AImageDecoder_setAndroidBitmapFormat(handle.decoder.as_ptr(), format) }
    }

    fn set_srgb(&self, handle: &mut Handle<'_>) -> i32 {
        let srgb = ndk_sys::ADataSpace::ADATASPACE_SRGB.0;
        // SAFETY: the decoder is live (`Handle`) and borrowed mutably.
        unsafe { ndk_sys::AImageDecoder_setDataSpace(handle.decoder.as_ptr(), srgb) }
    }

    fn sampled_size(&self, handle: &Handle<'_>, sample: i32) -> Result<(i32, i32), i32> {
        let (mut width, mut height) = (0, 0);
        // SAFETY: the decoder is live (`Handle`), and `width` and `height` are live out-parameters.
        let code = unsafe {
            ndk_sys::AImageDecoder_computeSampledSize(
                handle.decoder.as_ptr(),
                sample,
                &raw mut width,
                &raw mut height,
            )
        };
        if code == plan::SUCCESS {
            Ok((width, height))
        } else {
            Err(code)
        }
    }

    fn set_target_size(&self, handle: &mut Handle<'_>, width: i32, height: i32) -> i32 {
        // SAFETY: the decoder is live (`Handle`) and borrowed mutably. The platform refuses a size
        // it cannot take.
        unsafe { ndk_sys::AImageDecoder_setTargetSize(handle.decoder.as_ptr(), width, height) }
    }

    fn minimum_stride(&self, handle: &mut Handle<'_>) -> usize {
        // SAFETY: the decoder is live (`Handle`).
        unsafe { ndk_sys::AImageDecoder_getMinimumStride(handle.decoder.as_ptr()) }
    }

    fn decode(&self, handle: &mut Handle<'_>, pixels: &mut [u8], stride: usize) -> i32 {
        // SAFETY: the decoder and the bytes it borrows are live (`Handle`). The pointer and the
        // size are one mutably borrowed slice's, and the platform refuses a stride or a size too
        // small for the picture.
        unsafe {
            ndk_sys::AImageDecoder_decodeImage(
                handle.decoder.as_ptr(),
                pixels.as_mut_ptr().cast::<c_void>(),
                stride,
                pixels.len(),
            )
        }
    }
}
