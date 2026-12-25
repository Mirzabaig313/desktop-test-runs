//! [`AndroidDecoder`]: the image port over the NDK's `AImageDecoder` (`imagedecoder.h`,
//! every function from API 30, the lowest the framework runs on), linked directly. The only
//! `unsafe` of the decoder is here.

use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::{self, NonNull};

use framebind_core::image::{DecodeAsk, DecodedImage, ImageDecoder, ImageError, ImageHeader};
use framebind_core::plugin::CancelToken;

use super::{DecoderCalls, decode_picture, picture_header, plan};

// `plan.rs` declares the values it reads for every target; here they are the NDK's.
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

/// The decoder `nativeCreate` installs on the app. It holds nothing: each call opens a platform
/// decoder of its own and deletes it, so calls on two threads share none.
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

/// A live `AImageDecoder`. Only [`AndroidDecoder::create`] makes one, and only
/// [`AndroidDecoder::delete`], which takes it by value, ends it, so while a handle exists its
/// pointer is live. It borrows the encoded bytes, which `AImageDecoder` reads until it is
/// deleted. The pointer makes it `!Send` and `!Sync`: an `AImageDecoder` stays on the thread
/// that made it, as the header asks (`imagedecoder.h:163-164`).
pub(super) struct Handle<'a> {
    decoder: NonNull<ndk_sys::AImageDecoder>,
    encoded: PhantomData<&'a [u8]>,
}

impl DecoderCalls for AndroidDecoder {
    type Handle<'a> = Handle<'a>;

    fn create<'a>(&self, encoded: &'a [u8]) -> Result<Handle<'a>, i32> {
        let mut decoder = ptr::null_mut();
        // SAFETY: the pointer and the length are one live slice's, which the handle borrows
        // until the decoder is deleted (the buffer must stay valid that long); `decoder` is
        // a live out-parameter.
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
        // The header promises a decoder on success; a null one is the platform's own failure.
        let decoder = NonNull::new(decoder).ok_or(plan::INTERNAL_ERROR)?;
        Ok(Handle {
            decoder,
            encoded: PhantomData,
        })
    }

    fn delete(&self, handle: Handle<'_>) {
        // SAFETY: the handle's decoder is live (`Handle`), and taking the handle by value
        // makes this its last use.
        unsafe { ndk_sys::AImageDecoder_delete(handle.decoder.as_ptr()) };
    }

    fn sides(&self, handle: &Handle<'_>) -> (i32, i32) {
        // SAFETY: the handle's decoder is live (`Handle`); it owns the header info, which lives
        // as long as it does, so through both reads.
        unsafe {
            let info = ndk_sys::AImageDecoder_getHeaderInfo(handle.decoder.as_ptr());
            (
                ndk_sys::AImageDecoderHeaderInfo_getWidth(info),
                ndk_sys::AImageDecoderHeaderInfo_getHeight(info),
            )
        }
    }

    fn alpha_flags(&self, handle: &Handle<'_>) -> i32 {
        // SAFETY: as in `sides`: a live decoder and the header info it owns.
        unsafe {
            let info = ndk_sys::AImageDecoder_getHeaderInfo(handle.decoder.as_ptr());
            ndk_sys::AImageDecoderHeaderInfo_getAlphaFlags(info)
        }
    }

    fn set_rgba_8888(&self, handle: &mut Handle<'_>) -> i32 {
        let format = ndk_sys::AndroidBitmapFormat::ANDROID_BITMAP_FORMAT_RGBA_8888.0 as i32;
        // SAFETY: the handle's decoder is live (`Handle`) and borrowed mutably for the call.
        unsafe { ndk_sys::AImageDecoder_setAndroidBitmapFormat(handle.decoder.as_ptr(), format) }
    }

    fn set_srgb(&self, handle: &mut Handle<'_>) -> i32 {
        let srgb = ndk_sys::ADataSpace::ADATASPACE_SRGB.0;
        // SAFETY: the handle's decoder is live (`Handle`) and borrowed mutably for the call.
        unsafe { ndk_sys::AImageDecoder_setDataSpace(handle.decoder.as_ptr(), srgb) }
    }

    fn sampled_size(&self, handle: &Handle<'_>, sample: i32) -> Result<(i32, i32), i32> {
        let (mut width, mut height) = (0, 0);
        // SAFETY: the handle's decoder is live (`Handle`); `width` and `height` are live
        // out-parameters.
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
        // SAFETY: the handle's decoder is live (`Handle`) and borrowed mutably for the call;
        // the platform refuses a size it cannot take.
        unsafe { ndk_sys::AImageDecoder_setTargetSize(handle.decoder.as_ptr(), width, height) }
    }

    fn minimum_stride(&self, handle: &mut Handle<'_>) -> usize {
        // SAFETY: the handle's decoder is live (`Handle`).
        unsafe { ndk_sys::AImageDecoder_getMinimumStride(handle.decoder.as_ptr()) }
    }

    fn decode(&self, handle: &mut Handle<'_>, pixels: &mut [u8], stride: usize) -> i32 {
        // SAFETY: the handle's decoder is live (`Handle`), and so are the encoded bytes it
        // borrows. The pointer and the size are one slice's, borrowed mutably for the call;
        // the platform writes within the size it is given and refuses a stride or a size too
        // small for the picture (`imagedecoder.h:635-656`).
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
