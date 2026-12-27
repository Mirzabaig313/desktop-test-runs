//! Apple's image decoder: ImageIO, through the hand-written declarations of `bindings.rs`.
//!
//! One decode runs on the calling thread (a pool thread of the image cache), each with its own
//! image source; no object outlives the call. The steps:
//!
//! 1. A `CFData` that borrows the encoded bytes (`kCFAllocatorNull`: Core Foundation frees
//!    nothing of them) and an image source over it that caches nothing.
//! 2. Before any of that, the container is walked (`framebind_host::picture_format`): ImageIO
//!    answers a truncated file's status as complete and decodes the part it has, so a file whose
//!    declared lengths pass its end, or that lacks its end marker, is refused, and a format not
//!    offered is unsupported, which keeps the parsers of the other formats ImageIO reads (TIFF,
//!    PDF, PSD and more) away from outside bytes. The type ImageIO answers for the source must be
//!    one offered for the format the walk matched (so an image sequence, `public.heics` or
//!    `public.avis`, in a box file is unsupported), and the source's status at index 0 must then
//!    be complete too. The walk refuses a file cut short in transfer (but a HEIF whose last box
//!    is an `mdat` of size 0 runs to the end of the file as given), not a crafted one whose
//!    chunks are each whole: that reaches ImageIO.
//! 3. The header's pixel width and height, turned upright by the EXIF orientation, checked
//!    against `MAX_SOURCE_SIDE_PX` and `MAX_SOURCE_PIXELS` before any pixel is decoded.
//! 4. A thumbnail at most at the ask's sides (`kCGImageSourceThumbnailMaxPixelSize` on the long
//!    side, never larger than the source), made from the full picture, upright and uncached.
//! 5. The thumbnail's own width and height checked against the ask and the decoded cap before
//!    the pixel buffer is made.
//! 6. The thumbnail drawn into a bitmap context over one `Zeroizing` buffer: sRGB, premultiplied
//!    RGBA, 8 bits a channel, rows top first.
//!
//! Every object made is held by an [`Owned`], released once on every path. What ImageIO and
//! Core Graphics allocate for themselves is not wiped. ImageIO's own memory for a thumbnail made
//! from the full picture can approach `MAX_SOURCE_PIXELS` × 4 bytes (about 432 MB) and a call
//! into it cannot be cancelled: the token is checked between the calls only.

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

/// The decoder `AppleHost` installs.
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
        // SAFETY: `thumbnail` is a live `CGImageRef` this call owns until it drops.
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
        // A thumbnail can carry an alpha channel its source lacks (a HEIC's does): every pixel
        // drawn at full alpha marks it opaque too, so the renderer can skip blending it.
        let (rgba, _) = pixels.as_chunks::<4>();
        let opaque = no_alpha || rgba.iter().all(|pixel| pixel[3] == u8::MAX);
        check_cancel(cancel)?;
        DecodedImage::new(width_px, height_px, opaque, pixels)
    }
}

/// The long side of the thumbnail for `ask`: the source scaled down to fit the ask with its
/// aspect kept, rounded down, and never past the source's own long side. Rounded down, the
/// short side ImageIO rounds from it stays within the ask too.
fn thumbnail_side(header: ImageHeader, ask: DecodeAsk) -> u64 {
    let (width, height) = (u64::from(header.width_px()), u64::from(header.height_px()));
    let long = width.max(height);
    let by_width = long * u64::from(ask.max_width_px()) / width;
    let by_height = long * u64::from(ask.max_height_px()) / height;
    by_width.min(by_height).min(long).max(1)
}

/// The thumbnail's sides as ImageIO answered them, checked before any pixel buffer is made.
///
/// # Errors
///
/// [`ImageError::Malformed`] for a side of 0; [`ImageError::TooManyPixels`] for a side past the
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

/// `image` drawn into a new wiping buffer of `width_px` by `height_px` premultiplied sRGB RGBA
/// pixels, rows top first. The sides passed [`thumbnail_sides`].
fn draw(image: &Owned, width_px: u32, height_px: u32) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    let (width, height) = (width_px as usize, height_px as usize);
    // `Zeroizing` from the moment it is made, so a refusal below drops it wiped.
    let mut pixels = Zeroizing::new(vec![0u8; width * height * 4]);
    #[cfg(test)]
    probe::count_buffer();
    // SAFETY: `COLOR_SPACE_SRGB` is a constant string Core Graphics defines, read once.
    let space = unsafe { bindings::CGColorSpaceCreateWithName(bindings::COLOR_SPACE_SRGB) };
    // SAFETY: a `Create` call, so the space is this call's to release, with its own function.
    let space =
        unsafe { Owned::new(space, bindings::CGColorSpaceRelease) }.ok_or(ImageError::Platform)?;
    // SAFETY: `pixels` holds `height` rows of `width * 4` bytes, 8 bits a component in the
    // premultiplied RGBA layout the bitmap info names; it outlives the context, which `context`
    // releases at the end of this block, before `pixels` is returned or dropped.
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
    // SAFETY: a `Create` call; released with `CGContextRelease`.
    let context =
        unsafe { Owned::new(context, bindings::CGContextRelease) }.ok_or(ImageError::Platform)?;
    let rect = CGRect {
        x: 0.0,
        y: 0.0,
        width: f64::from(width_px),
        height: f64::from(height_px),
    };
    // SAFETY: a live context over `pixels` and a live image, both owned here; the draw writes
    // only into the context's buffer, whose size the context was made with.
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

/// One Core Foundation or Core Graphics object this crate holds a reference to, released once
/// when it drops, with the release function of its type.
pub(crate) struct Owned {
    object: NonNull<c_void>,
    release: unsafe extern "C" fn(CFTypeRef),
}

impl Owned {
    /// Holds `object`, or `None` for NULL.
    ///
    /// # Safety
    ///
    /// `object` is NULL or an object the caller owns one reference to (a `Create` or `Copy`
    /// call's answer, or one retained), and `release` releases that type of object.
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
        // SAFETY: `new`'s duty: this holds one reference to the object, given back once here,
        // with the release function of its type.
        unsafe { (self.release)(self.object.as_ptr()) };
    }
}

/// A dictionary of `pairs`, its keys and values retained by it.
fn dictionary(pairs: &[(CFRef, CFTypeRef)]) -> Result<Owned, ImageError> {
    let keys: Vec<CFTypeRef> = pairs.iter().map(|&(key, _)| key).collect();
    let values: Vec<CFTypeRef> = pairs.iter().map(|&(_, value)| value).collect();
    // SAFETY: `keys` and `values` hold `pairs.len()` live objects each; the type callbacks
    // retain them for the dictionary, which this call then owns.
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
    // SAFETY: a `Create` call, so this call owns it; released with `CFRelease`.
    unsafe { Owned::new(made, bindings::CFRelease) }.ok_or(ImageError::Platform)
}

/// An image source over borrowed bytes. `Drop` releases the source first, so the data's release,
/// as its field drops after, is its last reference.
struct Source<'a> {
    /// `Some` until the drop.
    source: Option<Owned>,
    /// Held for its release only; the tests read its retain count.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "held for its release, after the source's")
    )]
    data: Owned,
    bytes: PhantomData<&'a [u8]>,
}

impl<'a> Source<'a> {
    /// A source over `encoded`, whose status is complete.
    fn open(encoded: &'a [u8], cancel: &CancelToken) -> Result<Source<'a>, ImageError> {
        check_cancel(cancel)?;
        if encoded.is_empty() {
            return Err(ImageError::Malformed);
        }
        if encoded.len() > MAX_ENCODED_IMAGE_BYTES {
            return Err(ImageError::TooLarge);
        }
        let format = check_whole(encoded)?;
        // SAFETY: `encoded` is `len` readable bytes that outlive the `CFData`: `Source` borrows
        // them for `'a` and drops the data before that ends. `kCFAllocatorNull` makes Core
        // Foundation free nothing of them. The length is at most `MAX_ENCODED_IMAGE_BYTES`, so
        // it fits a `CFIndex`.
        let data = unsafe {
            bindings::CFDataCreateWithBytesNoCopy(
                ptr::null(),
                encoded.as_ptr(),
                encoded.len() as isize,
                bindings::ALLOCATOR_NULL,
            )
        };
        // SAFETY: a `Create` call; released with `CFRelease`.
        let data = unsafe { Owned::new(data, bindings::CFRelease) }.ok_or(ImageError::Platform)?;
        // SAFETY: the key and value are constants of ImageIO and Core Foundation.
        let options =
            dictionary(&[unsafe { (bindings::SOURCE_SHOULD_CACHE, bindings::BOOLEAN_FALSE) }])?;
        // SAFETY: a live `CFData` and dictionary; the source retains the data while it lives.
        let source =
            unsafe { bindings::CGImageSourceCreateWithData(data.as_ptr(), options.as_ptr()) };
        let mut opened = Source {
            source: None,
            data,
            bytes: PhantomData,
        };
        // SAFETY: a `Create` call; an image source is a Core Foundation object, released with
        // `CFRelease`.
        opened.source = unsafe { Owned::new(source, bindings::CFRelease) };
        let image_source = opened.source.as_ref().ok_or(ImageError::Unsupported)?;
        if !type_is_offered(image_source, format) {
            return Err(ImageError::Unsupported);
        }
        // SAFETY: a live image source; index 0 is asked whether the source holds it or not.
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

    /// The properties of the picture at index 0, not cached.
    fn properties(&self) -> Result<Owned, ImageError> {
        // SAFETY: the key and value are constants of ImageIO and Core Foundation.
        let options =
            dictionary(&[unsafe { (bindings::SOURCE_SHOULD_CACHE, bindings::BOOLEAN_FALSE) }])?;
        // SAFETY: a live image source whose status at 0 is complete, and a live dictionary.
        let properties = unsafe {
            bindings::CGImageSourceCopyPropertiesAtIndex(self.image_source(), 0, options.as_ptr())
        };
        // SAFETY: a `Copy` call; released with `CFRelease`.
        unsafe { Owned::new(properties, bindings::CFRelease) }.ok_or(ImageError::Malformed)
    }

    /// The upright thumbnail whose long side is at most `long_side_px`, made from the full
    /// picture and not cached.
    fn thumbnail(&self, long_side_px: u64) -> Result<Owned, ImageError> {
        let long_side = i64::try_from(long_side_px).map_err(|_| ImageError::TooManyPixels)?;
        // SAFETY: `long_side` is an `i64`, the type `kCFNumberSInt64Type` names, and lives for
        // the call.
        let size = unsafe {
            bindings::CFNumberCreate(
                ptr::null(),
                NUMBER_SINT64,
                (&raw const long_side).cast::<c_void>(),
            )
        };
        // SAFETY: a `Create` call; released with `CFRelease`.
        let size = unsafe { Owned::new(size, bindings::CFRelease) }.ok_or(ImageError::Platform)?;
        // SAFETY: the keys and the booleans are constants of ImageIO and Core Foundation.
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
        // SAFETY: a live image source whose status at 0 is complete, and a live dictionary.
        let image = unsafe {
            bindings::CGImageSourceCreateThumbnailAtIndex(self.image_source(), 0, options.as_ptr())
        };
        // SAFETY: a `Create` call; released with `CGImageRelease`.
        unsafe { Owned::new(image, bindings::CGImageRelease) }.ok_or(ImageError::Malformed)
    }
}

impl Drop for Source<'_> {
    fn drop(&mut self) {
        // The source goes first, so the data's release below is its last reference and no
        // object holds the borrowed bytes once this returns.
        self.source.take();
        #[cfg(test)]
        probe::note_data_retains(&self.data);
    }
}

/// The longest type name an offered format has, with its NUL, rounded up: the longest,
/// `org.webmproject.webp`, is 20 bytes, 21 with its NUL. A longer type does not fit and is not
/// offered.
const MAX_TYPE_BYTES: usize = 32;

/// Whether the type ImageIO answers for `source` is offered for `format`, the format the walk
/// matched.
fn type_is_offered(source: &Owned, format: Format) -> bool {
    // SAFETY: a live image source; the type is not retained for us and lives while the source
    // does, which outlives this call.
    let uti = unsafe { bindings::CGImageSourceGetType(source.as_ptr()) };
    if uti.is_null() {
        return false;
    }
    let mut buffer = [0u8; MAX_TYPE_BYTES];
    // SAFETY: a live `CFString` and `buffer`, `MAX_TYPE_BYTES` writable bytes, the length passed;
    // the call writes a NUL-terminated ASCII string within it or answers false.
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

/// Whether `uti`, the type `CGImageSourceGetType` answers, is one the decoder offers for a
/// file the walk matched as `format`.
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

/// The picture's upright sides from its `properties`, checked against the source caps.
fn header_of(properties: &Owned) -> Result<ImageHeader, ImageError> {
    // SAFETY: the keys are ImageIO's constants.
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

/// The 64-bit number `properties` holds at `key`, or `None` when it holds none or another type.
fn number(properties: &Owned, key: CFRef) -> Option<i64> {
    // SAFETY: a live dictionary and a constant key; the value is not retained for us and lives
    // while the dictionary does, which outlives this call.
    let value = unsafe { bindings::CFDictionaryGetValue(properties.as_ptr(), key) };
    if value.is_null() {
        return None;
    }
    // SAFETY: `value` is a live object of the dictionary.
    let is_number = unsafe { bindings::CFGetTypeID(value) == bindings::CFNumberGetTypeID() };
    if !is_number {
        return None;
    }
    let mut out = 0i64;
    // SAFETY: `value` is a `CFNumber` (checked above) and `out` is the `i64` the type names.
    let exact = unsafe {
        bindings::CFNumberGetValue(value, NUMBER_SINT64, (&raw mut out).cast::<c_void>())
    };
    (exact != 0).then_some(out)
}
