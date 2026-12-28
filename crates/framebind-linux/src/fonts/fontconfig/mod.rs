//! Calls `libfontconfig`, loaded with `dlopen`. Without the library the app gets a start-up error
//! instead of a binary that does not load.
//!
//! The declarations follow `fontconfig/fontconfig.h`. `FcConfigSetDefaultSubstitute` is missing in
//! older versions. Their `FcDefaultSubstitute` takes no config, so fontconfig may load its
//! configuration a second time and keep it for the life of the process.

use std::ffi::{CStr, c_char, c_int, c_uchar, c_void};
use std::ptr::{self, NonNull};

use super::{MAX_FONT_PATH_BYTES, SortedFont, SortedFonts, tags_of};
use crate::owned_object::Owned;

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// 2 in both glibc's `bits/dlfcn.h` and Apple's `<dlfcn.h>`.
const RTLD_NOW: c_int = 2;

/// The name without the development package.
#[cfg(target_os = "linux")]
const LIBFONTCONFIG: &CStr = c"libfontconfig.so.1";

const FC_TRUE: c_int = 1;
/// The first entry of `FcResult`.
const FC_RESULT_MATCH: c_int = 0;
/// The first entry of `FcMatchKind`.
const FC_MATCH_PATTERN: c_int = 0;
const FC_LANG_EQUAL: c_int = 0;

/// fontconfig's own format names (`TrueType`, `CFF`, `Type 1`) are shorter.
const MAX_FORMAT_BYTES: usize = 32;

/// Opaque types.
#[repr(C)]
struct FcConfig([u8; 0]);
#[repr(C)]
struct FcPattern([u8; 0]);
#[repr(C)]
struct FcLangSet([u8; 0]);
#[repr(C)]
struct FcCharSet([u8; 0]);

#[repr(C)]
struct FcFontSet {
    nfont: c_int,
    sfont: c_int,
    fonts: *mut *mut FcPattern,
}

#[derive(Clone, Copy)]
struct Library {
    init_load_config_and_fonts: unsafe extern "C" fn() -> *mut FcConfig,
    config_destroy: unsafe extern "C" fn(*mut FcConfig),
    config_substitute: unsafe extern "C" fn(*mut FcConfig, *mut FcPattern, c_int) -> c_int,
    /// `None` in older versions, which use `default_substitute`.
    config_set_default_substitute: Option<unsafe extern "C" fn(*mut FcConfig, *mut FcPattern)>,
    default_substitute: unsafe extern "C" fn(*mut FcPattern),
    pattern_create: unsafe extern "C" fn() -> *mut FcPattern,
    pattern_destroy: unsafe extern "C" fn(*mut FcPattern),
    pattern_add_string:
        unsafe extern "C" fn(*mut FcPattern, *const c_char, *const c_uchar) -> c_int,
    pattern_get_string:
        unsafe extern "C" fn(*const FcPattern, *const c_char, c_int, *mut *mut c_uchar) -> c_int,
    pattern_get_integer:
        unsafe extern "C" fn(*const FcPattern, *const c_char, c_int, *mut c_int) -> c_int,
    pattern_get_lang_set:
        unsafe extern "C" fn(*const FcPattern, *const c_char, c_int, *mut *mut FcLangSet) -> c_int,
    lang_set_has_lang: unsafe extern "C" fn(*const FcLangSet, *const c_uchar) -> c_int,
    font_sort: unsafe extern "C" fn(
        *mut FcConfig,
        *mut FcPattern,
        c_int,
        *mut *mut FcCharSet,
        *mut c_int,
    ) -> *mut FcFontSet,
    font_set_destroy: unsafe extern "C" fn(*mut FcFontSet),
}

impl Library {
    /// `None` if the library is not installed or lacks a required function.
    fn open(name: &CStr) -> Option<Library> {
        // SAFETY: `name` is NUL-terminated. The handle is never closed, so every address found in
        // it stays valid. Loading runs the initialisers of the system's own fontconfig, which is
        // trusted.
        let handle = NonNull::new(unsafe { dlopen(name.as_ptr(), RTLD_NOW) })?;
        // SAFETY: `handle` is live and never closed, and each name is NUL-terminated. `dlsym`
        // returns null or the library's function of that name, as `from_symbols` requires.
        unsafe { Library::from_symbols(|name| dlsym(handle.as_ptr(), name.as_ptr())) }
    }

    /// Looks every function up through `address`.
    ///
    /// # Safety For the name of a function in `fontconfig.h`, `address` returns null or a function
    /// with that C signature, valid for the life of the process.
    unsafe fn from_symbols(address: impl Fn(&CStr) -> *mut c_void) -> Option<Library> {
        // SAFETY: each field has the C signature of the function of that name, and the caller
        // guarantees what `address` returns.
        unsafe {
            Some(Library {
                init_load_config_and_fonts: function(address(c"FcInitLoadConfigAndFonts"))?,
                config_destroy: function(address(c"FcConfigDestroy"))?,
                config_substitute: function(address(c"FcConfigSubstitute"))?,
                config_set_default_substitute: function(address(c"FcConfigSetDefaultSubstitute")),
                default_substitute: function(address(c"FcDefaultSubstitute"))?,
                pattern_create: function(address(c"FcPatternCreate"))?,
                pattern_destroy: function(address(c"FcPatternDestroy"))?,
                pattern_add_string: function(address(c"FcPatternAddString"))?,
                pattern_get_string: function(address(c"FcPatternGetString"))?,
                pattern_get_integer: function(address(c"FcPatternGetInteger"))?,
                pattern_get_lang_set: function(address(c"FcPatternGetLangSet"))?,
                lang_set_has_lang: function(address(c"FcLangSetHasLang"))?,
                font_sort: function(address(c"FcFontSort"))?,
                font_set_destroy: function(address(c"FcFontSetDestroy"))?,
            })
        }
    }

    /// Fills in what `pattern` leaves open, the user's language among them.
    ///
    /// # Safety `config` and `pattern` are live objects of this library.
    unsafe fn set_defaults(&self, config: *mut FcConfig, pattern: *mut FcPattern) {
        // SAFETY: both are live, as the caller guarantees, and neither function keeps them.
        unsafe {
            match self.config_set_default_substitute {
                Some(substitute) => substitute(config, pattern),
                None => (self.default_substitute)(pattern),
            }
        }
    }
}

/// `None` if `address` is null.
///
/// # Safety `address` is null or a function of the `extern "C"` pointer type `F`, valid for the
/// life of the process.
unsafe fn function<F: Copy>(address: *mut c_void) -> Option<F> {
    const {
        assert!(size_of::<F>() == size_of::<*mut c_void>());
    }
    if address.is_null() {
        return None;
    }
    // SAFETY: `address` is a non-null function of type `F`, as the caller guarantees, and both
    // types have the same size, checked above.
    Some(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address) })
}

/// The answer of `FcFontSort`.
pub(super) struct SortedSet {
    library: Library,
    /// Before `_config`, so it is dropped first: its fonts belong to the config.
    set: Owned<FcFontSet>,
    _config: Owned<FcConfig>,
}

/// The system's fonts for `sans-serif`, best first. `None` if the library is missing or gives no
/// list.
#[cfg(target_os = "linux")]
pub(super) fn sorted_fonts() -> Option<SortedSet> {
    sort(Library::open(LIBFONTCONFIG)?)
}

/// The sorted list of `library`.
///
/// fontconfig takes the language from the locale itself. A tag with a territory it does not know
/// (`ja-JP`) would rank the Japanese font lower. The list is trimmed: fonts that add no character
/// are left out.
fn sort(library: Library) -> Option<SortedSet> {
    // SAFETY: takes no argument. The caller owns the returned config.
    let config = unsafe {
        Owned::new(
            (library.init_load_config_and_fonts)(),
            library.config_destroy,
        )
    }?;
    // SAFETY: takes no argument. The caller owns the returned pattern.
    let pattern = unsafe { Owned::new((library.pattern_create)(), library.pattern_destroy) }?;
    // SAFETY: the pattern is live, both strings are NUL-terminated, and fontconfig copies the
    // value.
    let added = unsafe {
        (library.pattern_add_string)(
            pattern.as_ptr(),
            c"family".as_ptr(),
            c"sans-serif".as_ptr().cast(),
        )
    };
    if added != FC_TRUE {
        return None;
    }
    let mut result = FC_RESULT_MATCH;
    // SAFETY: `config` and `pattern` are live. `FcFontSort` accepts a null `csp` and writes one
    // `FcResult` to `result`. The caller owns the returned set.
    let set = unsafe {
        if (library.config_substitute)(config.as_ptr(), pattern.as_ptr(), FC_MATCH_PATTERN)
            != FC_TRUE
        {
            return None;
        }
        library.set_defaults(config.as_ptr(), pattern.as_ptr());
        Owned::new(
            (library.font_sort)(
                config.as_ptr(),
                pattern.as_ptr(),
                FC_TRUE,
                ptr::null_mut(),
                &mut result,
            ),
            library.font_set_destroy,
        )
    }?;
    Some(SortedSet {
        library,
        set,
        _config: config,
    })
}

impl SortedSet {
    /// The pattern at `at`, live as long as the set.
    fn pattern(&self, at: usize) -> Option<NonNull<FcPattern>> {
        if at >= self.len() {
            return None;
        }
        // SAFETY: the set is live, and `at` is below `len`, so `fonts` is not null and holds a
        // pointer there.
        NonNull::new(unsafe { *(*self.set.as_ptr()).fonts.add(at) })
    }

    /// Copies the first value of `object`. `None` if there is none or it is longer than `max`
    /// bytes.
    fn string(&self, pattern: NonNull<FcPattern>, object: &CStr, max: usize) -> Option<Vec<u8>> {
        let mut value: *mut c_uchar = ptr::null_mut();
        // SAFETY: `pattern` belongs to the live set, `object` is NUL-terminated, and `value` takes
        // one pointer.
        let result = unsafe {
            (self.library.pattern_get_string)(pattern.as_ptr(), object.as_ptr(), 0, &mut value)
        };
        if result != FC_RESULT_MATCH || value.is_null() {
            return None;
        }
        // SAFETY: on a match `value` is a NUL-terminated string of the pattern, which lives as long
        // as the set.
        unsafe { copy_bounded(value, max) }
    }

    /// The tags of the languages the font covers.
    fn tags(&self, pattern: NonNull<FcPattern>) -> Vec<&'static str> {
        let mut languages: *mut FcLangSet = ptr::null_mut();
        // SAFETY: as in `string`, with a pointer to a language set.
        let result = unsafe {
            (self.library.pattern_get_lang_set)(
                pattern.as_ptr(),
                c"lang".as_ptr(),
                0,
                &mut languages,
            )
        };
        if result != FC_RESULT_MATCH || languages.is_null() {
            return Vec::new();
        }
        tags_of(|language| {
            // SAFETY: on a match `languages` belongs to the pattern, which lives as long as the
            // set. `language` is NUL-terminated.
            let found =
                unsafe { (self.library.lang_set_has_lang)(languages, language.as_ptr().cast()) };
            found == FC_LANG_EQUAL
        })
    }
}

impl SortedFonts for SortedSet {
    fn len(&self) -> usize {
        // SAFETY: the set is live, and both fields are copied out.
        let (count, fonts) = unsafe {
            let set = self.set.as_ptr();
            ((*set).nfont, (*set).fonts)
        };
        if fonts.is_null() {
            return 0;
        }
        usize::try_from(count).unwrap_or(0)
    }

    fn font(&self, at: usize) -> Option<SortedFont> {
        let pattern = self.pattern(at)?;
        let file = self.string(pattern, c"file", MAX_FONT_PATH_BYTES)?;
        let mut index: c_int = 0;
        // SAFETY: as in `string`, with one `int`.
        let result = unsafe {
            (self.library.pattern_get_integer)(pattern.as_ptr(), c"index".as_ptr(), 0, &mut index)
        };
        if result != FC_RESULT_MATCH {
            return None;
        }
        Some(SortedFont {
            file,
            index,
            format: self
                .string(pattern, c"fontformat", MAX_FORMAT_BYTES)
                .unwrap_or_default(),
            tags: self.tags(pattern),
        })
    }
}

/// Copies the string at `text` up to its NUL. `None` if the first `max + 1` bytes have none.
///
/// # Safety `text` is readable up to its NUL or for `max + 1` bytes, and does not change during the
/// call.
unsafe fn copy_bounded(text: *const c_uchar, max: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    for at in 0..=max {
        // SAFETY: `at` is at most `max` and no earlier byte was the NUL, so the caller guarantees
        // that this one is readable.
        let byte = unsafe { *text.add(at) };
        if byte == 0 {
            return Some(bytes);
        }
        bytes.push(byte);
    }
    None
}

#[cfg(test)]
mod tests;
