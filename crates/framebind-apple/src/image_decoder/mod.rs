//! Apple's image decoder, over ImageIO. A decode runs on the calling thread, and no object outlives
//! the call.
//!
//! `framebind_host::picture_format` walks the file first. ImageIO reports a cut file as complete,
//! and it reads formats that are not offered here, whose parsers must not see bytes from outside.
//! The walk does not catch a crafted file whose chunks are whole.
//!
//! The size is checked in the header before any pixel is decoded, and again on the thumbnail before
//! the pixel buffer is made. That buffer is wiped on drop. ImageIO's own memory is not, and it can
//! reach `MAX_SOURCE_PIXELS` × 4 bytes. A call into ImageIO cannot be cancelled, so the token is
//! checked between the calls.

use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::{self, NonNull};

use framebind_core::image::{
    DecodeAsk, DecodedImage, ImageDecoder, ImageError, ImageHeader, MAX_DECODED_IMAGE_BYTES,
    MAX_ENCODED_IMAGE_BYTES, Zeroizing,
};
use framebind_core::plugin::CancelToken;
use framebind_host::picture_format::{Format, check_whole};

use bindings::{
    ALPHA_NONE, ALPHA_NONE_SKIP_FIRST, ALPHA_NONE_SKIP_LAST, BITMAP_PREMULTIPLIED_RGBA, CFRef,
    CFTypeRef, CGRect, CGRef, IMAGE_STATUS_COMPLETE, IMAGE_STATUS_UNKNOWN_TYPE, NUMBER_SINT64,
};

pub(crate) mod bindings;
#[cfg(test)]
pub(crate) mod probe;
#[cfg(test)]
mod tests;

pub(crate) struct AppleDecoder;

impl ImageDecoder for AppleDecoder {
    fn header(&self, encoded: &[u8], cancel: &CancelToken) -> Result<ImageHeader, ImageError> {
        let source = Source::open(encoded, cancel)?;
        header_of(&source.properties()?)
    }

    fn decode(
        &self,
        encoded: &[u8],
        ask: DecodeAsk,
        cancel: &CancelToken,
    ) -> Result<DecodedImage, ImageError> {
        let source = Source::open(encoded, cancel)?;
        let properties = source.properties()?;
        let header = header_of(&properties)?;
        drop(properties);
        check_cancel(cancel)?;
        let thumbnail = source.thumbnail(thumbnail_side(header, ask))?;
        check_cancel(cancel)?;
        // SAFETY: `thumbnail` is a live image, owned here.
        let (width, height) = unsafe {
            (
                bindings::CGImageGetWidth(thumbnail.as_ptr()),
                bindings::CGImageGetHeight(thumbnail.as_ptr()),
            )
        };
        let (width_px, height_px) = thumbnail_sides(width, height, ask)?;
        // SAFETY: as above.
        let alpha = unsafe { bindings::CGImageGetAlphaInfo(thumbnail.as_ptr()) };
        let no_alpha = matches!(
            alpha,
            ALPHA_NONE | ALPHA_NONE_SKIP_LAST | ALPHA_NONE_SKIP_FIRST
        );
        let pixels = draw(&thumbnail, width_px, height_px)?;
        // A thumbnail can have an alpha channel that its source lacks, such as a HEIC's. The
        // renderer can skip the blending when every pixel is opaque.
        let (rgba, _) = pixels.as_chunks::<4>();
        let opaque = no_alpha || rgba.iter().all(|pixel| pixel[3] == u8::MAX);
        check_cancel(cancel)?;
        DecodedImage::new(width_px, height_px, opaque, pixels)
    }
}

/// The long side of the thumbnail: the source fitted into the ask, never larger than the source.
/// Rounded down, so that the short side ImageIO works out stays within the ask too.
fn thumbnail_side(header: ImageHeader, ask: DecodeAsk) -> u64 {
    let (width, height) = (u64::from(header.width_px()), u64::from(header.height_px()));
    let long = width.max(height);
    let by_width = long * u64::from(ask.max_width_px()) / width;
    let by_height = long * u64::from(ask.max_height_px()) / height;
    by_width.min(by_height).min(long).max(1)
}

/// Checks the thumbnail's sides before a pixel buffer is made.
///
/// # Errors
///
/// [`ImageError::Malformed`] for a side of 0, and [`ImageError::TooManyPixels`] for a side past the
/// ask or a picture past [`MAX_DECODED_IMAGE_BYTES`].
pub(crate) fn thumbnail_sides(
    width: usize,
    height: usize,
    ask: DecodeAsk,
) -> Result<(u32, u32), ImageError> {
    if width == 0 || height == 0 {
        return Err(ImageError::Malformed);
    }
    let width_px = u32::try_from(width).map_err(|_| ImageError::TooManyPixels)?;
    let height_px = u32::try_from(height).map_err(|_| ImageError::TooManyPixels)?;
    if width_px > ask.max_width_px() || height_px > ask.max_height_px() {
        return Err(ImageError::TooManyPixels);
    }
    let bytes = u64::from(width_px) * u64::from(height_px) * 4;
    if bytes > MAX_DECODED_IMAGE_BYTES as u64 {
        return Err(ImageError::TooManyPixels);
    }
    Ok((width_px, height_px))
}

/// Draws `image` into a new buffer of premultiplied sRGB RGBA pixels, top row first. The sides
/// passed [`thumbnail_sides`].
fn draw(image: &Owned, width_px: u32, height_px: u32) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    let (width, height) = (width_px as usize, height_px as usize);
    let mut pixels = Zeroizing::new(vec![0u8; width * height * 4]);
    #[cfg(test)]
    probe::count_buffer();
    // SAFETY: a constant string of Core Graphics.
    let space = unsafe { bindings::CGColorSpaceCreateWithName(bindings::COLOR_SPACE_SRGB) };
    // SAFETY: a `Create` call, so the space is owned here and released with its own function.
    let space =
        unsafe { Owned::new(space, bindings::CGColorSpaceRelease) }.ok_or(ImageError::Platform)?;
    // SAFETY: `pixels` holds `height` rows of `width * 4` bytes in the layout the bitmap info
    // names. It outlives the context, which is dropped below before `pixels` is returned.
    let context = unsafe {
        bindings::CGBitmapContextCreate(
            pixels.as_mut_ptr().cast::<c_void>(),
            width,
            height,
            8,
            width * 4,
            space.as_ptr(),
            BITMAP_PREMULTIPLIED_RGBA,
        )
    };
    // SAFETY: a `Create` call, released with `CGContextRelease`.
    let context =
        unsafe { Owned::new(context, bindings::CGContextRelease) }.ok_or(ImageError::Platform)?;
    let rect = CGRect {
        x: 0.0,
        y: 0.0,
        width: f64::from(width_px),
        height: f64::from(height_px),
    };
    // SAFETY: a live context over `pixels` and a live image, both owned here. The draw writes only
    // into the context's buffer.
    unsafe { bindings::CGContextDrawImage(context.as_ptr(), rect, image.as_ptr()) };
    drop(context);
    Ok(pixels)
}

fn check_cancel(cancel: &CancelToken) -> Result<(), ImageError> {
    if cancel.is_cancelled() {
        return Err(ImageError::Cancelled);
    }
    Ok(())
}

/// A reference to a Core Foundation or Core Graphics object, released on drop with the function of
/// its type.
pub(crate) struct Owned {
    object: NonNull<c_void>,
    release: unsafe extern "C" fn(CFTypeRef),
}

impl Owned {
    /// `None` for NULL.
    ///
    /// # Safety
    ///
    /// `object` is NULL or an object the caller owns one reference to, from a `Create` or `Copy`
    /// call, and `release` releases that type of object.
    pub(crate) unsafe fn new(
        object: CFTypeRef,
        release: unsafe extern "C" fn(CFTypeRef),
    ) -> Option<Owned> {
        let object = NonNull::new(object.cast_mut())?;
        #[cfg(test)]
        probe::count_made();
        Some(Owned { object, release })
    }

    pub(crate) fn as_ptr(&self) -> CFTypeRef {
        self.object.as_ptr()
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        #[cfg(test)]
        probe::count_released();
        // SAFETY: by `new`'s contract this holds one reference, given back once with the function
        // of its type.
        unsafe { (self.release)(self.object.as_ptr()) };
    }
}

fn dictionary(pairs: &[(CFRef, CFTypeRef)]) -> Result<Owned, ImageError> {
    let keys: Vec<CFTypeRef> = pairs.iter().map(|&(key, _)| key).collect();
    let values: Vec<CFTypeRef> = pairs.iter().map(|&(_, value)| value).collect();
    // SAFETY: both lists hold `pairs.len()` live objects. The type callbacks make the dictionary
    // retain them.
    let made = unsafe {
        bindings::CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            pairs.len() as isize,
            &raw const bindings::TYPE_DICTIONARY_KEY_CALL_BACKS,
            &raw const bindings::TYPE_DICTIONARY_VALUE_CALL_BACKS,
        )
    };
    // SAFETY: a `Create` call, released with `CFRelease`.
    unsafe { Owned::new(made, bindings::CFRelease) }.ok_or(ImageError::Platform)
}

/// An image source over borrowed bytes. The source has to be released before the data.
struct Source<'a> {
    source: Option<Owned>,
    /// Held for its release. The tests read its retain count.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "held for its release, after the source's")
    )]
    data: Owned,
    bytes: PhantomData<&'a [u8]>,
}

impl<'a> Source<'a> {
    /// A source whose file is whole and of an offered type.
    fn open(encoded: &'a [u8], cancel: &CancelToken) -> Result<Source<'a>, ImageError> {
        check_cancel(cancel)?;
        if encoded.is_empty() {
            return Err(ImageError::Malformed);
        }
        if encoded.len() > MAX_ENCODED_IMAGE_BYTES {
            return Err(ImageError::TooLarge);
        }
        let format = check_whole(encoded)?;
        // SAFETY: `encoded` outlives the `CFData`: `Source` borrows it for `'a` and drops the data
        // before that ends. With `kCFAllocatorNull` Core Foundation does not free the bytes. The
        // length is at most `MAX_ENCODED_IMAGE_BYTES`, so it fits a `CFIndex`.
        let data = unsafe {
            bindings::CFDataCreateWithBytesNoCopy(
                ptr::null(),
                encoded.as_ptr(),
                encoded.len() as isize,
                bindings::ALLOCATOR_NULL,
            )
        };
        // SAFETY: a `Create` call, released with `CFRelease`.
        let data = unsafe { Owned::new(data, bindings::CFRelease) }.ok_or(ImageError::Platform)?;
        // SAFETY: constants of ImageIO and Core Foundation.
        let options =
            dictionary(&[unsafe { (bindings::SOURCE_SHOULD_CACHE, bindings::BOOLEAN_FALSE) }])?;
        // SAFETY: live objects. The source retains the data.
        let source =
            unsafe { bindings::CGImageSourceCreateWithData(data.as_ptr(), options.as_ptr()) };
        let mut opened = Source {
            source: None,
            data,
            bytes: PhantomData,
        };
        // SAFETY: a `Create` call. An image source is released with `CFRelease`.
        opened.source = unsafe { Owned::new(source, bindings::CFRelease) };
        let image_source = opened.source.as_ref().ok_or(ImageError::Unsupported)?;
        if !type_is_offered(image_source, format) {
            return Err(ImageError::Unsupported);
        }
        // SAFETY: a live image source. An index it does not hold is allowed.
        let status = unsafe { bindings::CGImageSourceGetStatusAtIndex(image_source.as_ptr(), 0) };
        match status {
            IMAGE_STATUS_COMPLETE => Ok(opened),
            IMAGE_STATUS_UNKNOWN_TYPE => Err(ImageError::Unsupported),
            _ => Err(ImageError::Malformed),
        }
    }

    fn image_source(&self) -> CGRef {
        self.source.as_ref().map_or(ptr::null(), Owned::as_ptr)
    }

    fn properties(&self) -> Result<Owned, ImageError> {
        // SAFETY: constants of ImageIO and Core Foundation.
        let options =
            dictionary(&[unsafe { (bindings::SOURCE_SHOULD_CACHE, bindings::BOOLEAN_FALSE) }])?;
        // SAFETY: a live image source and a live dictionary.
        let properties = unsafe {
            bindings::CGImageSourceCopyPropertiesAtIndex(self.image_source(), 0, options.as_ptr())
        };
        // SAFETY: a `Copy` call, released with `CFRelease`.
        unsafe { Owned::new(properties, bindings::CFRelease) }.ok_or(ImageError::Malformed)
    }

    /// Made from the full picture and turned upright.
    fn thumbnail(&self, long_side_px: u64) -> Result<Owned, ImageError> {
        let long_side = i64::try_from(long_side_px).map_err(|_| ImageError::TooManyPixels)?;
        // SAFETY: `long_side` is an `i64`, as `kCFNumberSInt64Type` says, and lives for the call.
        let size = unsafe {
            bindings::CFNumberCreate(
                ptr::null(),
                NUMBER_SINT64,
                (&raw const long_side).cast::<c_void>(),
            )
        };
        // SAFETY: a `Create` call, released with `CFRelease`.
        let size = unsafe { Owned::new(size, bindings::CFRelease) }.ok_or(ImageError::Platform)?;
        // SAFETY: constants of ImageIO and Core Foundation.
        let pairs = unsafe {
            [
                (bindings::SOURCE_SHOULD_CACHE, bindings::BOOLEAN_FALSE),
                (
                    bindings::THUMBNAIL_FROM_IMAGE_ALWAYS,
                    bindings::BOOLEAN_TRUE,
                ),
                (bindings::THUMBNAIL_WITH_TRANSFORM, bindings::BOOLEAN_TRUE),
                (bindings::THUMBNAIL_MAX_PIXEL_SIZE, size.as_ptr()),
            ]
        };
        let options = dictionary(&pairs)?;
        #[cfg(test)]
        probe::count_thumbnail();
        // SAFETY: a live image source and a live dictionary.
        let image = unsafe {
            bindings::CGImageSourceCreateThumbnailAtIndex(self.image_source(), 0, options.as_ptr())
        };
        // SAFETY: a `Create` call, released with `CGImageRelease`.
        unsafe { Owned::new(image, bindings::CGImageRelease) }.ok_or(ImageError::Malformed)
    }
}

impl Drop for Source<'_> {
    fn drop(&mut self) {
        // Releases the source first, so that nothing holds the borrowed bytes after the data's
        // release.
        self.source.take();
        #[cfg(test)]
        probe::note_data_retains(&self.data);
    }
}

/// Room for the longest type offered, `org.webmproject.webp`. A longer one does not fit and is
/// refused.
const MAX_TYPE_BYTES: usize = 32;

/// Whether ImageIO found the format that the walk matched. An image sequence in a HEIF file has a
/// type of its own and is refused.
fn type_is_offered(source: &Owned, format: Format) -> bool {
    // SAFETY: a live image source. The type is not retained and lives as long as the source.
    let uti = unsafe { bindings::CGImageSourceGetType(source.as_ptr()) };
    if uti.is_null() {
        return false;
    }
    let mut buffer = [0u8; MAX_TYPE_BYTES];
    // SAFETY: a live `CFString`, and `buffer` has the length passed. The call writes a
    // NUL-terminated string within it or answers false.
    let written = unsafe {
        bindings::CFStringGetCString(
            uti,
            buffer.as_mut_ptr(),
            MAX_TYPE_BYTES as isize,
            bindings::STRING_ENCODING_ASCII,
        )
    };
    if written == 0 {
        return false;
    }
    let Some(end) = buffer.iter().position(|&byte| byte == 0) else {
        return false;
    };
    allows(format, &buffer[..end])
}

fn allows(format: Format, uti: &[u8]) -> bool {
    let allowed: &[&[u8]] = match format {
        Format::Png => &[b"public.png"],
        Format::Jpeg => &[b"public.jpeg"],
        Format::Gif => &[b"com.compuserve.gif"],
        Format::WebP => &[b"org.webmproject.webp"],
        Format::Boxes => &[b"public.heic", b"public.heif", b"public.avif"],
        Format::Bmp => &[b"com.microsoft.bmp"],
    };
    allowed.contains(&uti)
}

/// The upright sides, checked against the limits of a source.
fn header_of(properties: &Owned) -> Result<ImageHeader, ImageError> {
    // SAFETY: constants of ImageIO.
    let (width_key, height_key, turn_key) = unsafe {
        (
            bindings::PROPERTY_PIXEL_WIDTH,
            bindings::PROPERTY_PIXEL_HEIGHT,
            bindings::PROPERTY_ORIENTATION,
        )
    };
    let width = number(properties, width_key).ok_or(ImageError::Malformed)?;
    let height = number(properties, height_key).ok_or(ImageError::Malformed)?;
    let turned = matches!(number(properties, turn_key), Some(5..=8));
    let side = |value: i64| u32::try_from(value).map_err(|_| ImageError::TooManyPixels);
    let (width, height) = (side(width)?, side(height)?);
    if turned {
        ImageHeader::new(height, width)
    } else {
        ImageHeader::new(width, height)
    }
}

/// `None` when there is no value at `key` or it is not a number.
fn number(properties: &Owned, key: CFRef) -> Option<i64> {
    // SAFETY: a live dictionary and a constant key. The value is not retained and lives as long as
    // the dictionary.
    let value = unsafe { bindings::CFDictionaryGetValue(properties.as_ptr(), key) };
    if value.is_null() {
        return None;
    }
    // SAFETY: a live object of the dictionary.
    let is_number = unsafe { bindings::CFGetTypeID(value) == bindings::CFNumberGetTypeID() };
    if !is_number {
        return None;
    }
    let mut out = 0i64;
    // SAFETY: `value` is a `CFNumber`, and `out` has the type that is asked for.
    let exact = unsafe {
        bindings::CFNumberGetValue(value, NUMBER_SINT64, (&raw mut out).cast::<c_void>())
    };
    (exact != 0).then_some(out)
}
