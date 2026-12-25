//! The ImageIO, Core Graphics and Core Foundation functions, types and constants the decoder and
//! the asset reader call, declared by hand: no `objc2-image-io` or `objc2-core-graphics`.
//!
//! Each declaration was read in the `MacOSX.sdk` 27.0 of Xcode-beta, under
//! `System/Library/Frameworks/`, at the header and line its comment names, with the availability
//! the header states; the iPhoneOS 27.0 SDK's copies of these headers are the same bytes. Each is
//! available from macOS 10.5 and iOS 9.0 or earlier, below the deployment targets (macOS 14.0,
//! iOS 16.0). A Core Foundation header with no availability macro declares a function as old as
//! Core Foundation itself. `declarations_match_the_sdk_headers` (an ignored test) reads the headers
//! again and finds each name at its line.
//!
//! Every object type is a pointer to an opaque structure, so each is a `*const c_void` here, and
//! every object this crate owns is released by the release function named with its type.

use std::ffi::c_void;

/// `CFBase.h:560`: `typedef signed long long CFIndex` under `__LLP64__`, `:565` `signed long`
/// otherwise; 64 bits on every Apple target.
pub(crate) type CFIndex = isize;
/// `CFBase.h:124`: `typedef unsigned char Boolean`.
pub(crate) type Boolean = u8;
/// `CFBase.h:557` and `:562`: `typedef unsigned long (long) CFTypeID`, 64 bits.
pub(crate) type CFTypeID = usize;
/// `CFBase.h`: `typedef const CF_BRIDGED_TYPE(id) void * CFTypeRef`, the type of any object.
pub(crate) type CFTypeRef = *const c_void;
/// A `CFStringRef`, `CFDataRef`, `CFDictionaryRef`, `CFNumberRef`, `CFBooleanRef`,
/// `CFAllocatorRef`, `CFBundleRef` or `CFURLRef`: each a pointer to an opaque structure.
pub(crate) type CFRef = *const c_void;
/// A `CGImageSourceRef`, `CGImageRef`, `CGContextRef` or `CGColorSpaceRef`.
pub(crate) type CGRef = *const c_void;

/// `CFCGTypes.h:45`: `typedef CGFLOAT_TYPE CGFloat`, `double` under `__LP64__` (`:30`), which
/// every Apple target this crate builds for is.
pub(crate) type CGFloat = f64;

/// `CGGeometry.h:47-50`: `struct CGRect { CGPoint origin; CGSize size; }`, each of those two
/// `CGFloat`s (`:20-24`, `:29-32`): 32 bytes, `size` at offset 16.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CGRect {
    pub(crate) x: CGFloat,
    pub(crate) y: CGFloat,
    pub(crate) width: CGFloat,
    pub(crate) height: CGFloat,
}

/// `CFDictionary.h:109` and `:160`: the key and value callbacks' structures, only ever passed by
/// address here.
#[repr(C)]
pub(crate) struct CFDictionaryCallBacks {
    _opaque: [u8; 0],
}

/// `CGImageSource.h:35-60`: `typedef CF_ENUM(int32_t, CGImageSourceStatus)`;
/// `kCGImageStatusComplete = 0` (`:59`), `kCGImageStatusUnknownType = -3` (`:47`).
pub(crate) type CGImageSourceStatus = i32;
pub(crate) const IMAGE_STATUS_COMPLETE: CGImageSourceStatus = 0;
pub(crate) const IMAGE_STATUS_UNKNOWN_TYPE: CGImageSourceStatus = -3;

/// `CGImage.h:22-31`: `typedef CF_ENUM(uint32_t, CGImageAlphaInfo)`, counted from 0:
/// `kCGImageAlphaNone` (`:23`), `kCGImageAlphaPremultipliedLast` (`:24`),
/// `kCGImageAlphaNoneSkipLast` (`:28`), `kCGImageAlphaNoneSkipFirst` (`:29`).
pub(crate) type CGImageAlphaInfo = u32;
pub(crate) const ALPHA_NONE: CGImageAlphaInfo = 0;
pub(crate) const ALPHA_PREMULTIPLIED_LAST: CGImageAlphaInfo = 1;
pub(crate) const ALPHA_NONE_SKIP_LAST: CGImageAlphaInfo = 5;
pub(crate) const ALPHA_NONE_SKIP_FIRST: CGImageAlphaInfo = 6;

/// `CGImage.h:46`: `kCGImageByteOrder32Big = (4 << 12)`, the components in memory in the order
/// the alpha info names: R, G, B, A.
pub(crate) const BYTE_ORDER_32_BIG: u32 = 4 << 12;

/// The `CGBitmapInfo` of the bitmap the decoder draws into: premultiplied RGBA, one byte a
/// channel in that order in memory.
pub(crate) const BITMAP_PREMULTIPLIED_RGBA: u32 = ALPHA_PREMULTIPLIED_LAST | BYTE_ORDER_32_BIG;

/// `CFNumber.h:36`: `kCFNumberSInt64Type = 4`, of `typedef CF_ENUM(CFIndex, CFNumberType)`.
pub(crate) const NUMBER_SINT64: CFIndex = 4;

/// `CFString.h:100`: `typedef UInt32 CFStringEncoding`.
pub(crate) type CFStringEncoding = u32;
/// `CFString.h:111`: `kCFStringEncodingASCII = 0x0600`.
pub(crate) const STRING_ENCODING_ASCII: CFStringEncoding = 0x0600;

// SAFETY: each declaration below has the C signature written above it, read in the header its
// comment names; each pointer type is an opaque object pointer (`*const c_void`), `size_t` is
// `usize`, `CFIndex` is `isize` and `Boolean` is `u8` on every Apple target.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    /// `CFData.h:28`: `CFDataRef CFDataCreateWithBytesNoCopy(CFAllocatorRef allocator,
    /// const UInt8 *bytes, CFIndex length, CFAllocatorRef bytesDeallocator)`.
    pub(crate) fn CFDataCreateWithBytesNoCopy(
        allocator: CFRef,
        bytes: *const u8,
        length: CFIndex,
        bytes_deallocator: CFRef,
    ) -> CFRef;
    /// `CFBase.h:781`: `void CFRelease(CFTypeRef cf)`; `cf` must not be NULL.
    pub(crate) fn CFRelease(cf: CFTypeRef);
    /// `CFBase.h:787`: `CFIndex CFGetRetainCount(CFTypeRef cf)`.
    #[cfg(test)]
    pub(crate) fn CFGetRetainCount(cf: CFTypeRef) -> CFIndex;
    /// `CFBase.h:772`: `CFTypeID CFGetTypeID(CFTypeRef cf)`.
    pub(crate) fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
    /// `CFDictionary.h:284`: `CFDictionaryRef CFDictionaryCreate(CFAllocatorRef allocator,
    /// const void **keys, const void **values, CFIndex numValues,
    /// const CFDictionaryKeyCallBacks *keyCallBacks,
    /// const CFDictionaryValueCallBacks *valueCallBacks)`.
    pub(crate) fn CFDictionaryCreate(
        allocator: CFRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        num_values: CFIndex,
        key_call_backs: *const CFDictionaryCallBacks,
        value_call_backs: *const CFDictionaryCallBacks,
    ) -> CFRef;
    /// `CFDictionary.h:514`: `const void *CFDictionaryGetValue(CFDictionaryRef theDict,
    /// const void *key)`; the value is not retained for the caller.
    pub(crate) fn CFDictionaryGetValue(the_dict: CFRef, key: CFTypeRef) -> CFTypeRef;
    /// `CFNumber.h:74`: `CFNumberRef CFNumberCreate(CFAllocatorRef allocator,
    /// CFNumberType theType, const void *valuePtr)`.
    pub(crate) fn CFNumberCreate(
        allocator: CFRef,
        the_type: CFIndex,
        value_ptr: *const c_void,
    ) -> CFRef;
    /// `CFNumber.h:105`: `Boolean CFNumberGetValue(CFNumberRef number, CFNumberType theType,
    /// void *valuePtr)`; false when the value was lossy or out of range.
    pub(crate) fn CFNumberGetValue(
        number: CFRef,
        the_type: CFIndex,
        value_ptr: *mut c_void,
    ) -> Boolean;
    /// `CFNumber.h:64`: `CFTypeID CFNumberGetTypeID(void)`.
    pub(crate) fn CFNumberGetTypeID() -> CFTypeID;
    /// `CFBundle.h:53`: `CFBundleRef CFBundleGetMainBundle(void)`; not retained for the caller.
    pub(crate) fn CFBundleGetMainBundle() -> CFRef;
    /// `CFBundle.h:118`: `CFURLRef CFBundleCopyResourcesDirectoryURL(CFBundleRef bundle)`.
    pub(crate) fn CFBundleCopyResourcesDirectoryURL(bundle: CFRef) -> CFRef;
    /// `CFURL.h:118`: `Boolean CFURLGetFileSystemRepresentation(CFURLRef url,
    /// Boolean resolveAgainstBase, UInt8 *buffer, CFIndex maxBufLen)`.
    pub(crate) fn CFURLGetFileSystemRepresentation(
        url: CFRef,
        resolve_against_base: Boolean,
        buffer: *mut u8,
        max_buf_len: CFIndex,
    ) -> Boolean;
    /// `CFString.h:294`: `Boolean CFStringGetCString(CFStringRef theString, char *buffer,
    /// CFIndex bufferSize, CFStringEncoding encoding)`; false when the string with its NUL does
    /// not fit `bufferSize` or does not convert.
    pub(crate) fn CFStringGetCString(
        the_string: CFRef,
        buffer: *mut u8,
        buffer_size: CFIndex,
        encoding: CFStringEncoding,
    ) -> Boolean;

    /// `CFBase.h:666`: `const CFAllocatorRef kCFAllocatorNull`, which frees nothing: the bytes
    /// of a `CFData` made with it stay the caller's.
    #[link_name = "kCFAllocatorNull"]
    pub(crate) static ALLOCATOR_NULL: CFRef;
    /// `CFDictionary.h:118`: `const CFDictionaryKeyCallBacks kCFTypeDictionaryKeyCallBacks`.
    #[link_name = "kCFTypeDictionaryKeyCallBacks"]
    pub(crate) static TYPE_DICTIONARY_KEY_CALL_BACKS: CFDictionaryCallBacks;
    /// `CFDictionary.h:169`: `const CFDictionaryValueCallBacks kCFTypeDictionaryValueCallBacks`.
    #[link_name = "kCFTypeDictionaryValueCallBacks"]
    pub(crate) static TYPE_DICTIONARY_VALUE_CALL_BACKS: CFDictionaryCallBacks;
    /// `CFNumber.h:21`: `const CFBooleanRef kCFBooleanTrue`.
    #[link_name = "kCFBooleanTrue"]
    pub(crate) static BOOLEAN_TRUE: CFRef;
    /// `CFNumber.h:23`: `const CFBooleanRef kCFBooleanFalse`.
    #[link_name = "kCFBooleanFalse"]
    pub(crate) static BOOLEAN_FALSE: CFRef;
}

// SAFETY: as for the block above; each function and constant is
// `IMAGEIO_AVAILABLE_STARTING(10.4, 4.0)`: macOS 10.4 and iOS 4.0.
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    /// `CGImageSource.h:295`: `CGImageSourceRef CGImageSourceCreateWithData(CFDataRef data,
    /// CFDictionaryRef options)`.
    pub(crate) fn CGImageSourceCreateWithData(data: CFRef, options: CFRef) -> CGRef;
    /// `CGImageSource.h:378`: `CFDictionaryRef CGImageSourceCopyPropertiesAtIndex(
    /// CGImageSourceRef isrc, size_t index, CFDictionaryRef options)`.
    pub(crate) fn CGImageSourceCopyPropertiesAtIndex(
        isrc: CGRef,
        index: usize,
        options: CFRef,
    ) -> CFRef;
    /// `CGImageSource.h:424`: `CGImageRef CGImageSourceCreateThumbnailAtIndex(
    /// CGImageSourceRef isrc, size_t index, CFDictionaryRef options)`.
    pub(crate) fn CGImageSourceCreateThumbnailAtIndex(
        isrc: CGRef,
        index: usize,
        options: CFRef,
    ) -> CGRef;
    /// `CGImageSource.h:508`: `CGImageSourceStatus CGImageSourceGetStatusAtIndex(
    /// CGImageSourceRef isrc, size_t index)`.
    pub(crate) fn CGImageSourceGetStatusAtIndex(isrc: CGRef, index: usize) -> CGImageSourceStatus;
    /// `CGImageSource.h:329`: `CFStringRef CGImageSourceGetType(CGImageSourceRef isrc)`, the
    /// type (a UTI) of the source, or NULL; not retained for the caller (a `Get` call).
    pub(crate) fn CGImageSourceGetType(isrc: CGRef) -> CFRef;

    /// `CGImageSource.h:129`: `const CFStringRef kCGImageSourceShouldCache`.
    #[link_name = "kCGImageSourceShouldCache"]
    pub(crate) static SOURCE_SHOULD_CACHE: CFRef;
    /// `CGImageSource.h:198`: `const CFStringRef kCGImageSourceCreateThumbnailFromImageAlways`.
    #[link_name = "kCGImageSourceCreateThumbnailFromImageAlways"]
    pub(crate) static THUMBNAIL_FROM_IMAGE_ALWAYS: CFRef;
    /// `CGImageSource.h:210`: `const CFStringRef kCGImageSourceThumbnailMaxPixelSize`.
    #[link_name = "kCGImageSourceThumbnailMaxPixelSize"]
    pub(crate) static THUMBNAIL_MAX_PIXEL_SIZE: CFRef;
    /// `CGImageSource.h:222`: `const CFStringRef kCGImageSourceCreateThumbnailWithTransform`.
    #[link_name = "kCGImageSourceCreateThumbnailWithTransform"]
    pub(crate) static THUMBNAIL_WITH_TRANSFORM: CFRef;
    /// `CGImageProperties.h:160`: `const CFStringRef kCGImagePropertyPixelHeight`.
    #[link_name = "kCGImagePropertyPixelHeight"]
    pub(crate) static PROPERTY_PIXEL_HEIGHT: CFRef;
    /// `CGImageProperties.h:166`: `const CFStringRef kCGImagePropertyPixelWidth`.
    #[link_name = "kCGImagePropertyPixelWidth"]
    pub(crate) static PROPERTY_PIXEL_WIDTH: CFRef;
    /// `CGImageProperties.h:212`: `const CFStringRef kCGImagePropertyOrientation`, the EXIF
    /// orientation 1 to 8; 5 to 8 turn the picture a quarter, so its upright sides swap.
    #[link_name = "kCGImagePropertyOrientation"]
    pub(crate) static PROPERTY_ORIENTATION: CFRef;
}

// SAFETY: as for the first block; the availability of each is written with it.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    /// `CGBitmapContext.h:77-80`: `CGContextRef CGBitmapContextCreate(void *data, size_t width,
    /// size_t height, size_t bitsPerComponent, size_t bytesPerRow, CGColorSpaceRef space,
    /// CGBitmapInfo bitmapInfo)`, macOS 10.0, iOS 2.0. `CGBitmapInfo` is a `uint32_t`.
    pub(crate) fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CGRef,
        bitmap_info: u32,
    ) -> CGRef;
    /// `CGContext.h:683-685`: `void CGContextDrawImage(CGContextRef c, CGRect rect,
    /// CGImageRef image)`, macOS 10.0, iOS 2.0.
    pub(crate) fn CGContextDrawImage(c: CGRef, rect: CGRect, image: CGRef);
    /// `CGContext.h:899`: `void CGContextRelease(CGContextRef c)`, macOS 10.0, iOS 2.0.
    pub(crate) fn CGContextRelease(c: CGRef);
    /// `CGColorSpace.h:335-336`: `CGColorSpaceRef CGColorSpaceCreateWithName(CFStringRef name)`,
    /// macOS 10.2, iOS 2.0.
    pub(crate) fn CGColorSpaceCreateWithName(name: CFRef) -> CGRef;
    /// `CGColorSpace.h:347`: `void CGColorSpaceRelease(CGColorSpaceRef space)`, macOS 10.0,
    /// iOS 2.0.
    pub(crate) fn CGColorSpaceRelease(space: CGRef);
    /// `CGImage.h:313`: `void CGImageRelease(CGImageRef image)`, macOS 10.0, iOS 2.0.
    pub(crate) fn CGImageRelease(image: CGRef);
    /// `CGImage.h:323`: `size_t CGImageGetWidth(CGImageRef image)`, macOS 10.0, iOS 2.0.
    pub(crate) fn CGImageGetWidth(image: CGRef) -> usize;
    /// `CGImage.h:328`: `size_t CGImageGetHeight(CGImageRef image)`, macOS 10.0, iOS 2.0.
    pub(crate) fn CGImageGetHeight(image: CGRef) -> usize;
    /// `CGImage.h:354-355`: `CGImageAlphaInfo CGImageGetAlphaInfo(CGImageRef image)`,
    /// macOS 10.0, iOS 2.0.
    pub(crate) fn CGImageGetAlphaInfo(image: CGRef) -> CGImageAlphaInfo;

    /// `CGColorSpace.h:93-94`: `const CFStringRef kCGColorSpaceSRGB`, macOS 10.5, iOS 9.0.
    #[link_name = "kCGColorSpaceSRGB"]
    pub(crate) static COLOR_SPACE_SRGB: CFRef;
}
