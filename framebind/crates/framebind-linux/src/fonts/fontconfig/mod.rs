//! `libfontconfig`'s sorted font list, through our own declarations of its C functions, found at
//! run time with `dlopen`, so a machine without the library gets the start-up error and not a
//! binary that does not load.
//!
//! Signatures, constants and the layout of `FcFontSet` are those of `fontconfig/fontconfig.h`
//! (read in 2.18.4); a library that lacks one of the functions counts as missing, but for
//! `FcConfigSetDefaultSubstitute`, which older ones do not have. The answer is held by
//! [`SortedSet`], whose strings are copied out one font at a time; it destroys fontconfig's
//! objects when it drops.
//!
//! What outlives it depends on that function. With it, every call names the config loaded here,
//! and only the library itself stays, loaded for the life of the process. Without it, the older
//! `FcDefaultSubstitute` takes no config: fontconfig may then load the whole configuration a
//! second time, into a config of its own for the process, which nothing here can free (2.18.4
//! does, when that function is called).

use std::ffi::{CStr, c_char, c_int, c_uchar, c_void};
use std::ptr::{self, NonNull};

use super::{MAX_FONT_PATH_BYTES, SortedFont, SortedFonts, tags_of};

unsafe extern "C" {
    /// `void *dlopen(const char *filename, int flags)`.
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    /// `void *dlsym(void *handle, const char *symbol)`: the symbol's address, or null.
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// `RTLD_NOW`: 2 in glibc's `bits/dlfcn.h` and Apple's `<dlfcn.h>` (where the tests run): bind
/// every symbol when the library is opened.
const RTLD_NOW: c_int = 2;

/// The library's run-time name, which distributions install without the development package.
#[cfg(target_os = "linux")]
const LIBFONTCONFIG: &CStr = c"libfontconfig.so.1";

/// `FcTrue`.
const FC_TRUE: c_int = 1;
/// `FcResultMatch`, the first entry of `FcResult`.
const FC_RESULT_MATCH: c_int = 0;
/// `FcMatchPattern`, the first entry of `FcMatchKind`.
const FC_MATCH_PATTERN: c_int = 0;
/// `FcLangEqual`.
const FC_LANG_EQUAL: c_int = 0;

/// The longest font format name read, in bytes; fontconfig's own (`TrueType`, `CFF`, `Type 1`,
/// ...) are all shorter. A longer one is no format the chain takes.
const MAX_FORMAT_BYTES: usize = 32;

/// fontconfig's opaque types.
#[repr(C)]
struct FcConfig([u8; 0]);
#[repr(C)]
struct FcPattern([u8; 0]);
#[repr(C)]
struct FcLangSet([u8; 0]);
#[repr(C)]
struct FcCharSet([u8; 0]);

/// `FcFontSet`: `nfont` patterns at `fonts`.
#[repr(C)]
struct FcFontSet {
    nfont: c_int,
    sfont: c_int,
    fonts: *mut *mut FcPattern,
}

/// The functions used, each with its C signature.
#[derive(Clone, Copy)]
struct Library {
    init_load_config_and_fonts: unsafe extern "C" fn() -> *mut FcConfig,
    config_destroy: unsafe extern "C" fn(*mut FcConfig),
    config_substitute: unsafe extern "C" fn(*mut FcConfig, *mut FcPattern, c_int) -> c_int,
    /// `None` in an older library, for which `default_substitute` stands in.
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
    /// The library `name` with every function found, or `None` when it is not installed or lacks
    /// one.
    fn open(name: &CStr) -> Option<Library> {
        // SAFETY: `name` is NUL-terminated. The handle is never closed, so the library stays
        // loaded, and every address found in it valid, for the life of the process. Loading runs
        // the library's initialisers; the system's fontconfig is trusted as every app on the
        // desktop trusts it.
        let handle = NonNull::new(unsafe { dlopen(name.as_ptr(), RTLD_NOW) })?;
        // SAFETY: `handle` is live and never closed, and each name is NUL-terminated, so `dlsym`
        // gives null or the address of the library's function of that name, for the life of the
        // process (`from_symbols`' duty).
        unsafe { Library::from_symbols(|name| dlsym(handle.as_ptr(), name.as_ptr())) }
    }

    /// The library whose functions `address` finds by name (null: it has none of that name), or
    /// `None` when it lacks one that is not optional.
    ///
    /// # Safety
    /// For each name of a function of `fontconfig.h`, `address` gives null or the address of a
    /// function with that function's C signature, valid for the life of the process.
    unsafe fn from_symbols(address: impl Fn(&CStr) -> *mut c_void) -> Option<Library> {
        // SAFETY: each field's type is the C signature `fontconfig.h` gives the function of that
        // name, and the address is null or such a function's (the caller's duty).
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

    /// Fills in what `pattern` leaves open (the language among them), from `config` where the
    /// library can be told which.
    ///
    /// # Safety
    /// `config` and `pattern` are live objects of this library.
    unsafe fn set_defaults(&self, config: *mut FcConfig, pattern: *mut FcPattern) {
        // SAFETY: both are live (the caller's duty), and neither function keeps them.
        unsafe {
            match self.config_set_default_substitute {
                Some(substitute) => substitute(config, pattern),
                None => (self.default_substitute)(pattern),
            }
        }
    }
}

/// The function at `address`, or `None` for null.
///
/// # Safety
/// `address` is null or the address of a function whose `extern "C"` function pointer type is
/// `F`, valid for the life of the process.
unsafe fn function<F: Copy>(address: *mut c_void) -> Option<F> {
    const {
        assert!(size_of::<F>() == size_of::<*mut c_void>());
    }
    if address.is_null() {
        return None;
    }
    // SAFETY: `address` is not null and is a function of type `F` (the caller's duty); the two
    // have one size, checked above.
    Some(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address) })
}

/// A fontconfig object this process owns, destroyed once, on drop.
struct Owned<T> {
    object: NonNull<T>,
    destroy: unsafe extern "C" fn(*mut T),
}

impl<T> Owned<T> {
    /// `object`, unless it is null.
    ///
    /// # Safety
    /// `object` is null, or a live fontconfig object that the caller owns and hands over, and
    /// `destroy` is the function that releases it.
    unsafe fn new(object: *mut T, destroy: unsafe extern "C" fn(*mut T)) -> Option<Owned<T>> {
        NonNull::new(object).map(|object| Owned { object, destroy })
    }

    fn as_ptr(&self) -> *mut T {
        self.object.as_ptr()
    }
}

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        // SAFETY: `object` is live and ours alone, and `destroy` releases it (`new`'s duty); it
        // is not used after this, its one drop.
        unsafe { (self.destroy)(self.object.as_ptr()) };
    }
}

/// The answer of `FcFontSort`.
pub(super) struct SortedSet {
    library: Library,
    /// Before `config`, so it goes first: its fonts are the config's.
    set: Owned<FcFontSet>,
    _config: Owned<FcConfig>,
}

/// The system's fonts for `sans-serif` and the user's language, best first. `None` when the
/// library is missing or gives no list.
#[cfg(target_os = "linux")]
pub(super) fn sorted_fonts() -> Option<SortedSet> {
    sort(Library::open(LIBFONTCONFIG)?)
}

/// [`sorted_fonts`] through `library`.
///
/// No language is set: fontconfig then takes the user's from the locale variables and brings it
/// to the form its fonts are tagged with (`ja_JP.UTF-8` is `ja`, `zh_TW` is `zh-tw`). A tag with
/// a territory its fonts do not name (`ja-JP`) ranks the Japanese font lower.
///
/// The list is trimmed: fontconfig leaves out a font that adds no character to the ones before
/// it, so the chain's bounded places do not go to the many styles of one family.
fn sort(library: Library) -> Option<SortedSet> {
    // SAFETY: no argument; the config returned, or null, is the caller's to destroy.
    let config = unsafe {
        Owned::new(
            (library.init_load_config_and_fonts)(),
            library.config_destroy,
        )
    }?;
    // SAFETY: as above, for the pattern.
    let pattern = unsafe { Owned::new((library.pattern_create)(), library.pattern_destroy) }?;
    // SAFETY: the pattern is live (`pattern` owns it), both strings are NUL-terminated, and
    // fontconfig copies the value.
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
    // SAFETY: `config` and `pattern` are live for every call. `FcFontSort` takes a null `csp` for
    // no character set wanted and writes one `FcResult` to `result`; the set it returns, or null,
    // is the caller's to destroy.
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
    /// The pattern at `at`, live while this set is, or `None` past the end or for a null one.
    fn pattern(&self, at: usize) -> Option<NonNull<FcPattern>> {
        if at >= self.len() {
            return None;
        }
        // SAFETY: the set is live (`set` owns it), and `at` is below `len`, so `fonts` is not
        // null and holds a pointer at `at`.
        NonNull::new(unsafe { *(*self.set.as_ptr()).fonts.add(at) })
    }

    /// The first value of `object` in `pattern`, copied, or `None` when it has none, or one
    /// longer than `max` bytes.
    fn string(&self, pattern: NonNull<FcPattern>, object: &CStr, max: usize) -> Option<Vec<u8>> {
        let mut value: *mut c_uchar = ptr::null_mut();
        // SAFETY: `pattern` is one of the live set's, `object` is NUL-terminated, and `value`
        // takes one pointer.
        let result = unsafe {
            (self.library.pattern_get_string)(pattern.as_ptr(), object.as_ptr(), 0, &mut value)
        };
        if result != FC_RESULT_MATCH || value.is_null() {
            return None;
        }
        // SAFETY: for a match, `value` is a NUL-terminated string of the pattern, which lives as
        // long as the set, borrowed for this call.
        unsafe { copy_bounded(value, max) }
    }

    /// The tags of the languages `pattern`'s font covers.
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
            // SAFETY: for a match, `languages` is a language set of the pattern, which lives as
            // long as the set, borrowed for this call; `language` is NUL-terminated.
            let found =
                unsafe { (self.library.lang_set_has_lang)(languages, language.as_ptr().cast()) };
            found == FC_LANG_EQUAL
        })
    }
}

impl SortedFonts for SortedSet {
    fn len(&self) -> usize {
        // SAFETY: the set is live (`set` owns it) and is read, not kept.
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

/// The bytes of the string at `text` before its NUL, or `None` when there is no NUL in its first
/// `max + 1` bytes, past which nothing is read.
///
/// # Safety
/// `text` points to a string that is readable up to its NUL, or for `max + 1` bytes, and does not
/// change during the call.
unsafe fn copy_bounded(text: *const c_uchar, max: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    for at in 0..=max {
        // SAFETY: no byte before `at` was the NUL and `at` is at most `max`, so this one is
        // readable (the caller's duty).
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
