//! The ImageIO, Core Graphics and Core Foundation declarations that the decoder and the asset
//! reader need, written by hand from the headers named below. All exist since macOS 10.5 and iOS
//! 9.0 or earlier. Every object type is a pointer to an opaque structure, `*const c_void` here.

use std::ffi::c_void;

/// `CFBase.h`: `typedef signed long CFIndex`.
pub(crate) type CFIndex = isize;
/// `CFBase.h`: `typedef unsigned char Boolean`.
pub(crate) type Boolean = u8;
/// `CFBase.h`: `typedef unsigned long CFTypeID`.
pub(crate) type CFTypeID = usize;
/// `CFBase.h`: `typedef const CF_BRIDGED_TYPE(id) void * CFTypeRef`, the type of any object.
pub(crate) type CFTypeRef = *const c_void;
/// A `CFStringRef`, `CFDataRef`, `CFDictionaryRef`, `CFNumberRef`, `CFBooleanRef`,
/// `CFAllocatorRef`, `CFBundleRef` or `CFURLRef`: each a pointer to an opaque structure.
pub(crate) type CFRef = *const c_void;
/// A `CGImageSourceRef`, `CGImageRef`, `CGContextRef` or `CGColorSpaceRef`.
pub(crate) type CGRef = *const c_void;

/// `CFCGTypes.h`: `double` on every 64-bit target.
pub(crate) type CGFloat = f64;

/// `CGGeometry.h`: a `CGPoint` and a `CGSize`, each two `CGFloat`s.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CGRect {
    pub(crate) x: CGFloat,
    pub(crate) y: CGFloat,
    pub(crate) width: CGFloat,
    pub(crate) height: CGFloat,
}

/// `CFDictionary.h`: the callback structures, passed only by address here.
#[repr(C)]
pub(crate) struct CFDictionaryCallBacks {
    _opaque: [u8; 0],
}

/// `CGImageSource.h`: `typedef CF_ENUM(int32_t, CGImageSourceStatus)`.
pub(crate) type CGImageSourceStatus = i32;
pub(crate) const IMAGE_STATUS_COMPLETE: CGImageSourceStatus = 0;
pub(crate) const IMAGE_STATUS_UNKNOWN_TYPE: CGImageSourceStatus = -3;

/// `CGImage.h`: `typedef CF_ENUM(uint32_t, CGImageAlphaInfo)`.
pub(crate) type CGImageAlphaInfo = u32;
pub(crate) const ALPHA_NONE: CGImageAlphaInfo = 0;
pub(crate) const ALPHA_PREMULTIPLIED_LAST: CGImageAlphaInfo = 1;
pub(crate) const ALPHA_NONE_SKIP_LAST: CGImageAlphaInfo = 5;
pub(crate) const ALPHA_NONE_SKIP_FIRST: CGImageAlphaInfo = 6;

/// `CGImage.h`: `kCGImageByteOrder32Big`, the components in memory in the order R, G, B, A.
pub(crate) const BYTE_ORDER_32_BIG: u32 = 4 << 12;

/// The `CGBitmapInfo` of the decoder's bitmap: premultiplied RGBA, one byte a channel.
pub(crate) const BITMAP_PREMULTIPLIED_RGBA: u32 = ALPHA_PREMULTIPLIED_LAST | BYTE_ORDER_32_BIG;

/// `CFNumber.h`: `kCFNumberSInt64Type = 4`, of `typedef CF_ENUM(CFIndex, CFNumberType)`.
pub(crate) const NUMBER_SINT64: CFIndex = 4;

/// `CFString.h`: `typedef UInt32 CFStringEncoding`.
pub(crate) type CFStringEncoding = u32;
/// `CFString.h`: `kCFStringEncodingASCII = 0x0600`.
pub(crate) const STRING_ENCODING_ASCII: CFStringEncoding = 0x0600;

// SAFETY: each declaration has the C signature written above it. `size_t` is `usize`, `CFIndex` is
// `isize` and `Boolean` is `u8` on every Apple target.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    /// `CFData.h`: `CFDataRef CFDataCreateWithBytesNoCopy(CFAllocatorRef allocator, const UInt8
    /// *bytes, CFIndex length, CFAllocatorRef bytesDeallocator)`.
    pub(crate) fn CFDataCreateWithBytesNoCopy(
        allocator: CFRef,
        bytes: *const u8,
        length: CFIndex,
        bytes_deallocator: CFRef,
    ) -> CFRef;
    /// `CFBase.h`: `void CFRelease(CFTypeRef cf)`; `cf` must not be NULL.
    pub(crate) fn CFRelease(cf: CFTypeRef);
    /// `CFBase.h`: `CFIndex CFGetRetainCount(CFTypeRef cf)`.
    #[cfg(test)]
    pub(crate) fn CFGetRetainCount(cf: CFTypeRef) -> CFIndex;
    /// `CFBase.h`: `CFTypeID CFGetTypeID(CFTypeRef cf)`.
    pub(crate) fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
    /// `CFDictionary.h`: `CFDictionaryRef CFDictionaryCreate(CFAllocatorRef allocator, const void
    /// **keys, const void **values, CFIndex numValues, const CFDictionaryKeyCallBacks
    /// *keyCallBacks, const CFDictionaryValueCallBacks *valueCallBacks)`.
    pub(crate) fn CFDictionaryCreate(
        allocator: CFRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        num_values: CFIndex,
        key_call_backs: *const CFDictionaryCallBacks,
        value_call_backs: *const CFDictionaryCallBacks,
    ) -> CFRef;
    /// `CFDictionary.h`: `const void *CFDictionaryGetValue(CFDictionaryRef theDict, const void
    /// *key)`; the value is not retained for the caller.
    pub(crate) fn CFDictionaryGetValue(the_dict: CFRef, key: CFTypeRef) -> CFTypeRef;
    /// `CFNumber.h`: `CFNumberRef CFNumberCreate(CFAllocatorRef allocator, CFNumberType theType,
    /// const void *valuePtr)`.
    pub(crate) fn CFNumberCreate(
        allocator: CFRef,
        the_type: CFIndex,
        value_ptr: *const c_void,
    ) -> CFRef;
    /// `CFNumber.h`: `Boolean CFNumberGetValue(CFNumberRef number, CFNumberType theType, void
    /// *valuePtr)`; false when the value was lossy or out of range.
    pub(crate) fn CFNumberGetValue(
        number: CFRef,
        the_type: CFIndex,
        value_ptr: *mut c_void,
    ) -> Boolean;
    /// `CFNumber.h`: `CFTypeID CFNumberGetTypeID(void)`.
    pub(crate) fn CFNumberGetTypeID() -> CFTypeID;
    /// `CFBundle.h`: `CFBundleRef CFBundleGetMainBundle(void)`; not retained for the caller.
    pub(crate) fn CFBundleGetMainBundle() -> CFRef;
    /// `CFBundle.h`: `CFURLRef CFBundleCopyResourcesDirectoryURL(CFBundleRef bundle)`.
    pub(crate) fn CFBundleCopyResourcesDirectoryURL(bundle: CFRef) -> CFRef;
    /// `CFURL.h`: `Boolean CFURLGetFileSystemRepresentation(CFURLRef url, Boolean
    /// resolveAgainstBase, UInt8 *buffer, CFIndex maxBufLen)`.
    pub(crate) fn CFURLGetFileSystemRepresentation(
        url: CFRef,
        resolve_against_base: Boolean,
        buffer: *mut u8,
        max_buf_len: CFIndex,
    ) -> Boolean;
    /// `CFString.h`: `Boolean CFStringGetCString(CFStringRef theString, char *buffer, CFIndex
    /// bufferSize, CFStringEncoding encoding)`; false when the string with its NUL does not fit
    /// `bufferSize` or does not convert.
    pub(crate) fn CFStringGetCString(
        the_string: CFRef,
        buffer: *mut u8,
        buffer_size: CFIndex,
        encoding: CFStringEncoding,
    ) -> Boolean;

    /// `CFBase.h`: `const CFAllocatorRef kCFAllocatorNull`, which frees nothing: the bytes of a
    /// `CFData` made with it stay the caller's.
    #[link_name = "kCFAllocatorNull"]
    pub(crate) static ALLOCATOR_NULL: CFRef;
    /// `CFDictionary.h`: `const CFDictionaryKeyCallBacks kCFTypeDictionaryKeyCallBacks`.
    #[link_name = "kCFTypeDictionaryKeyCallBacks"]
    pub(crate) static TYPE_DICTIONARY_KEY_CALL_BACKS: CFDictionaryCallBacks;
    /// `CFDictionary.h`: `const CFDictionaryValueCallBacks kCFTypeDictionaryValueCallBacks`.
    #[link_name = "kCFTypeDictionaryValueCallBacks"]
    pub(crate) static TYPE_DICTIONARY_VALUE_CALL_BACKS: CFDictionaryCallBacks;
    /// `CFNumber.h`: `const CFBooleanRef kCFBooleanTrue`.
    #[link_name = "kCFBooleanTrue"]
    pub(crate) static BOOLEAN_TRUE: CFRef;
    /// `CFNumber.h`: `const CFBooleanRef kCFBooleanFalse`.
    #[link_name = "kCFBooleanFalse"]
    pub(crate) static BOOLEAN_FALSE: CFRef;
}

// SAFETY: as for the block above.
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    /// `CGImageSource.h`: `CGImageSourceRef CGImageSourceCreateWithData(CFDataRef data,
    /// CFDictionaryRef options)`.
    pub(crate) fn CGImageSourceCreateWithData(data: CFRef, options: CFRef) -> CGRef;
    /// `CGImageSource.h`: `CFDictionaryRef CGImageSourceCopyPropertiesAtIndex( CGImageSourceRef
    /// isrc, size_t index, CFDictionaryRef options)`.
    pub(crate) fn CGImageSourceCopyPropertiesAtIndex(
        isrc: CGRef,
        index: usize,
        options: CFRef,
    ) -> CFRef;
    /// `CGImageSource.h`: `CGImageRef CGImageSourceCreateThumbnailAtIndex( CGImageSourceRef isrc,
    /// size_t index, CFDictionaryRef options)`.
    pub(crate) fn CGImageSourceCreateThumbnailAtIndex(
        isrc: CGRef,
        index: usize,
        options: CFRef,
    ) -> CGRef;
    /// `CGImageSource.h`: `CGImageSourceStatus CGImageSourceGetStatusAtIndex( CGImageSourceRef
    /// isrc, size_t index)`.
    pub(crate) fn CGImageSourceGetStatusAtIndex(isrc: CGRef, index: usize) -> CGImageSourceStatus;
    /// `CGImageSource.h`: `CFStringRef CGImageSourceGetType(CGImageSourceRef isrc)`, the type (a
    /// UTI) of the source, or NULL; not retained for the caller (a `Get` call).
    pub(crate) fn CGImageSourceGetType(isrc: CGRef) -> CFRef;

    /// `CGImageSource.h`: `const CFStringRef kCGImageSourceShouldCache`.
    #[link_name = "kCGImageSourceShouldCache"]
    pub(crate) static SOURCE_SHOULD_CACHE: CFRef;
    /// `CGImageSource.h`: `const CFStringRef kCGImageSourceCreateThumbnailFromImageAlways`.
    #[link_name = "kCGImageSourceCreateThumbnailFromImageAlways"]
    pub(crate) static THUMBNAIL_FROM_IMAGE_ALWAYS: CFRef;
    /// `CGImageSource.h`: `const CFStringRef kCGImageSourceThumbnailMaxPixelSize`.
    #[link_name = "kCGImageSourceThumbnailMaxPixelSize"]
    pub(crate) static THUMBNAIL_MAX_PIXEL_SIZE: CFRef;
    /// `CGImageSource.h`: `const CFStringRef kCGImageSourceCreateThumbnailWithTransform`.
    #[link_name = "kCGImageSourceCreateThumbnailWithTransform"]
    pub(crate) static THUMBNAIL_WITH_TRANSFORM: CFRef;
    /// `CGImageProperties.h`: `const CFStringRef kCGImagePropertyPixelHeight`.
    #[link_name = "kCGImagePropertyPixelHeight"]
    pub(crate) static PROPERTY_PIXEL_HEIGHT: CFRef;
    /// `CGImageProperties.h`: `const CFStringRef kCGImagePropertyPixelWidth`.
    #[link_name = "kCGImagePropertyPixelWidth"]
    pub(crate) static PROPERTY_PIXEL_WIDTH: CFRef;
    /// `CGImageProperties.h`: `const CFStringRef kCGImagePropertyOrientation`, the EXIF orientation
    /// 1 to 8; 5 to 8 turn the picture a quarter, so its upright sides swap.
    #[link_name = "kCGImagePropertyOrientation"]
    pub(crate) static PROPERTY_ORIENTATION: CFRef;
}

// SAFETY: as for the blocks above.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    /// `CGBitmapContext.h`: `CGContextRef CGBitmapContextCreate(void *data, size_t width, size_t
    /// height, size_t bitsPerComponent, size_t bytesPerRow, CGColorSpaceRef space, CGBitmapInfo
    /// bitmapInfo)`. `CGBitmapInfo` is a `uint32_t`.
    pub(crate) fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CGRef,
        bitmap_info: u32,
    ) -> CGRef;
    /// `CGContext.h`: `void CGContextDrawImage(CGContextRef c, CGRect rect, CGImageRef image)`.
    pub(crate) fn CGContextDrawImage(c: CGRef, rect: CGRect, image: CGRef);
    /// `CGContext.h`: `void CGContextRelease(CGContextRef c)`.
    pub(crate) fn CGContextRelease(c: CGRef);
    /// `CGColorSpace.h`: `CGColorSpaceRef CGColorSpaceCreateWithName(CFStringRef name)`.
    pub(crate) fn CGColorSpaceCreateWithName(name: CFRef) -> CGRef;
    /// `CGColorSpace.h`: `void CGColorSpaceRelease(CGColorSpaceRef space)`.
    pub(crate) fn CGColorSpaceRelease(space: CGRef);
    /// `CGImage.h`: `void CGImageRelease(CGImageRef image)`.
    pub(crate) fn CGImageRelease(image: CGRef);
    /// `CGImage.h`: `size_t CGImageGetWidth(CGImageRef image)`.
    pub(crate) fn CGImageGetWidth(image: CGRef) -> usize;
    /// `CGImage.h`: `size_t CGImageGetHeight(CGImageRef image)`.
    pub(crate) fn CGImageGetHeight(image: CGRef) -> usize;
    /// `CGImage.h`: `CGImageAlphaInfo CGImageGetAlphaInfo(CGImageRef image)`.
    pub(crate) fn CGImageGetAlphaInfo(image: CGRef) -> CGImageAlphaInfo;

    /// `CGColorSpace.h`: `const CFStringRef kCGColorSpaceSRGB`.
    #[link_name = "kCGColorSpaceSRGB"]
    pub(crate) static COLOR_SPACE_SRGB: CFRef;
}
