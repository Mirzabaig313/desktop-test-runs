//! Makes a Framebind app for Windows and Linux.
//!
//! The app is a binary crate with one [`app!`] line in its `src/main.rs`. The line installs the
//! global allocator and writes `fn main`, which calls [`run`] of the host crate for the target:
//! `framebind-windows` or `framebind-linux`. An app also builds for any other target, but there
//! [`run`] only returns [`UNSUPPORTED_PLATFORM_EXIT_CODE`].
//!
//! The default feature `pictures` decodes picture files: PNG, JPEG, WebP and the first frame of a
//! GIF. Without it a picture file is `ImageError::Unavailable`.

#![forbid(unsafe_code)]

/// The screens that Framebind's own lab opens an app on,
/// [outside the version promise](framebind_host#what-is-promised). Needs the `lab` feature.
#[cfg(feature = "lab")]
pub use framebind_host::LabScreen;
pub use framebind_host::app_config::{
    CLOSED_EXIT_CODE, START_REFUSED_EXIT_CODE, UNSUPPORTED_PLATFORM_EXIT_CODE, WindowIdentity,
};
pub use framebind_host::{AppConfig, CaptureHiding, ZeroOnFree, ZeroOnFreeChoice};
/// What an app asks of the renderer, passed with [`AppConfig::with_renderer`].
pub use framebind_render::renderer_config::{
    BackendPreference, RendererConfig, RendererStage, StageChoice,
};

#[cfg(target_os = "linux")]
pub use framebind_linux::run;
#[cfg(target_os = "windows")]
pub use framebind_windows::run;

#[cfg(test)]
mod tests;

/// Starts nothing on a target without a desktop host. Writes `start_error=UnsupportedPlatform` to
/// standard error and returns [`UNSUPPORTED_PLATFORM_EXIT_CODE`].
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn run(_config: fn() -> AppConfig, _choice: ZeroOnFreeChoice) -> i32 {
    framebind_host::app_config::write_stderr_line(
        framebind_host::app_config::UNSUPPORTED_PLATFORM_LINE,
    );
    UNSUPPORTED_PLATFORM_EXIT_CODE
}

/// The key that acknowledges `zero_on_free = off`.
const ZERO_ON_FREE_KEY: &[u8] = b"security.off.zero-on-free";

/// TOML allows a byte order mark at the start of a file.
const BYTE_ORDER_MARK: &[u8] = "\u{FEFF}".as_bytes();

/// The longest reason that `security.off.zero-on-free` may give, in characters. The Android
/// manifest's `security.off.*` reasons have the same limit.
///
/// For [`app!`] only, [outside the version promise](framebind_host#what-is-promised).
pub const MAX_ZERO_ON_FREE_REASON_CHARS: usize = 512;

/// Checks that `text`, an app's `framebind-app.toml`, gives a reason for
/// `app!(.., zero_on_free = off)`. In a `const` item, as in [`app!`], a missing reason is a compile
/// error.
///
/// The file must hold this line once, before any `[table]` header:
///
/// ```toml
/// security.off.zero-on-free = "<reason>"
/// ```
///
/// The reason is 1 to [`MAX_ZERO_ON_FREE_REASON_CHARS`] characters in double quotes, not only
/// spaces, without `\`, `"` or control characters. A `#` comment may follow it.
///
/// The check reads lines, not TOML, and refuses what it cannot be sure of. Only blank lines,
/// comments and one-line `key = value` lines may come before the reason. A string, an array or an
/// inline table that goes on past its line is refused there.
///
/// ```
/// const _: () = framebind_desktop::require_zero_on_free_reason(
///     "security.off.zero-on-free = \"the app's allocator wipes on free\"\n",
/// );
/// ```
///
/// ```compile_fail,E0080
/// const _: () =
///     framebind_desktop::require_zero_on_free_reason("security.off.zero-on-free = \"\"\n");
/// ```
///
/// # Panics
///
/// When `text` holds no such line. The message names the file and the key, and never shows the
/// file's text.
///
/// For [`app!`] only, [outside the version promise](framebind_host#what-is-promised).
pub const fn require_zero_on_free_reason(text: &str) {
    if !holds_zero_on_free_reason(text) {
        panic!(
            "framebind-app.toml holds no `security.off.zero-on-free = \"<reason>\"` line, which \
             `app!(.., zero_on_free = off)` needs: one top-level line, given once, after only \
             blank lines, comments and one-line `key = value` lines"
        );
    }
}

const fn holds_zero_on_free_reason(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut start = match after_prefix(bytes, 0, bytes.len(), BYTE_ORDER_MARK) {
        Some(after) => after,
        None => 0,
    };
    let mut found = false;
    while start < bytes.len() {
        let end = line_end(bytes, start);
        let first = skip_blanks(bytes, start, end);
        if first < end && bytes[first] == b'[' {
            // Every key after a table header belongs to that table.
            return found;
        }
        if names_the_key(bytes, first, end) {
            // A second definition is refused, as is one in another form.
            if found || !is_reason_line(bytes, first, end) {
                return false;
            }
            found = true;
        } else if !found && !is_plain_line(bytes, first, end) {
            return false;
        }
        start = end + 1;
    }
    found
}

/// Whether the line, without its leading blanks, defines the key or a key below it.
/// `security.off.zero-on-free-x` is another key.
const fn names_the_key(bytes: &[u8], first: usize, end: usize) -> bool {
    match after_prefix(bytes, first, end, ZERO_ON_FREE_KEY) {
        Some(after) => after == end || !is_bare_key_byte(bytes[after]),
        None => false,
    }
}

/// Whether `byte` may be part of a TOML bare key.
const fn is_bare_key_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

/// Whether the line, without its leading blanks, is blank, a comment, or a `key = value` that ends
/// on this line.
const fn is_plain_line(bytes: &[u8], first: usize, end: usize) -> bool {
    if first == end || (bytes[first] == b'\r' && first + 1 == end) || bytes[first] == b'#' {
        return true;
    }
    let starts_a_key =
        is_bare_key_byte(bytes[first]) || bytes[first] == b'"' || bytes[first] == b'\'';
    starts_a_key
        && holds_byte(bytes, first, end, b'=')
        && !holds_triple_quote(bytes, first, end)
        && !leaves_a_bracket_open(bytes, first, end)
}

/// Whether an array or an inline table goes on past `end`. Brackets inside strings count too, so a
/// few valid lines are refused.
const fn leaves_a_bracket_open(bytes: &[u8], mut at: usize, end: usize) -> bool {
    let mut depth: i64 = 0;
    while at < end {
        match bytes[at] {
            b'[' | b'{' => depth += 1,
            b']' | b'}' => depth -= 1,
            _ => {}
        }
        at += 1;
    }
    depth > 0
}

const fn holds_byte(bytes: &[u8], mut at: usize, end: usize, byte: u8) -> bool {
    while at < end {
        if bytes[at] == byte {
            return true;
        }
        at += 1;
    }
    false
}

/// Whether `bytes[at..end]` holds `"""` or `'''`, which open a multi-line string.
const fn holds_triple_quote(bytes: &[u8], mut at: usize, end: usize) -> bool {
    while at + 2 < end {
        let byte = bytes[at];
        if (byte == b'"' || byte == b'\'') && bytes[at + 1] == byte && bytes[at + 2] == byte {
            return true;
        }
        at += 1;
    }
    false
}

/// The index of the `\n` that ends the line, or the text's length.
const fn line_end(bytes: &[u8], start: usize) -> usize {
    let mut at = start;
    while at < bytes.len() && bytes[at] != b'\n' {
        at += 1;
    }
    at
}

const fn skip_blanks(bytes: &[u8], mut at: usize, end: usize) -> usize {
    while at < end && (bytes[at] == b' ' || bytes[at] == b'\t') {
        at += 1;
    }
    at
}

/// Whether the line, without its leading blanks, is the key, `=` and a reason, followed only by
/// blanks, a comment or a `\r`.
const fn is_reason_line(bytes: &[u8], first: usize, end: usize) -> bool {
    let Some(after_key) = after_prefix(bytes, first, end, ZERO_ON_FREE_KEY) else {
        return false;
    };
    let equals = skip_blanks(bytes, after_key, end);
    if equals >= end || bytes[equals] != b'=' {
        return false;
    }
    let open = skip_blanks(bytes, equals + 1, end);
    if open >= end || bytes[open] != b'"' {
        return false;
    }
    let Some(close) = reason_end(bytes, open + 1, end) else {
        return false;
    };
    let rest = skip_blanks(bytes, close + 1, end);
    rest == end || bytes[rest] == b'#' || (bytes[rest] == b'\r' && rest + 1 == end)
}

/// The index after `key`, if `bytes[at..end]` starts with it.
const fn after_prefix(bytes: &[u8], at: usize, end: usize, key: &[u8]) -> Option<usize> {
    if end - at < key.len() {
        return None;
    }
    let mut i = 0;
    while i < key.len() {
        if bytes[at + i] != key[i] {
            return None;
        }
        i += 1;
    }
    Some(at + key.len())
}

/// The index of the `"` that closes the reason starting at `start`, if the reason is valid (see
/// [`require_zero_on_free_reason`]).
const fn reason_end(bytes: &[u8], start: usize, end: usize) -> Option<usize> {
    let (mut at, mut chars, mut visible) = (start, 0, false);
    while at < end {
        let byte = bytes[at];
        if byte == b'"' {
            return if visible { Some(at) } else { None };
        }
        let c1 = byte == 0xC2 && at + 1 < end && bytes[at + 1] >= 0x80 && bytes[at + 1] <= 0x9F;
        if byte < 0x20 || byte == 0x7F || byte == b'\\' || c1 {
            return None;
        }
        // Count characters, not UTF-8 continuation bytes.
        if byte & 0xC0 != 0x80 {
            chars += 1;
        }
        if chars > MAX_ZERO_ON_FREE_REASON_CHARS {
            return None;
        }
        visible |= byte != b' ';
        at += 1;
    }
    None
}

/// Checks the window's title and app id that [`app!`] read from the build's variables. Returns
/// `None` when neither is set. An app calls [`app!`], not this.
///
/// # Panics
///
/// When only one is set, or a value is not valid. The message names the variable, never its value.
#[doc(hidden)]
pub const fn __declared_identity(
    title: Option<&'static str>,
    app_id: Option<&'static str>,
) -> Option<WindowIdentity> {
    match (title, app_id) {
        (None, None) => None,
        (Some(title), Some(app_id)) => {
            if !WindowIdentity::is_title(title) {
                panic!(concat!(
                    crate::__title_variable!(),
                    " is not a window title: 1 to 50 printable ASCII characters, none of \
                     `<>&\"'\\`, not starting with `@`, `?` or a space, not ending with a space"
                ));
            }
            if !WindowIdentity::is_app_id(app_id) {
                panic!(concat!(
                    crate::__app_id_variable!(),
                    " is not an app id: 3 to 247 bytes of ASCII letters, digits, `_` and `.`, \
                     at least two segments, each starting with a letter"
                ));
            }
            Some(WindowIdentity::new(title, app_id))
        }
        _ => panic!(concat!(
            "set both ",
            crate::__title_variable!(),
            " and ",
            crate::__app_id_variable!(),
            ", or neither: `framebind build` sets both from framebind-desktop.properties"
        )),
    }
}

/// Declares the app: writes `fn main` and installs the global allocator. Use it once, in a
/// `src/main.rs` that has no `fn main` of its own.
///
/// ```no_run
/// framebind_desktop::app!(|| framebind_desktop::AppConfig::new(framebind_gallery::gallery));
/// ```
///
/// The argument is a function or a closure that returns the [`AppConfig`]. The three forms are the
/// same as in `framebind_android::app!` and `framebind_apple::app!`:
///
/// - `app!(config)` zeroes every heap block when it is freed, before the system allocator gets it
///   back. [`ZeroOnFree`] lists what that does not cover.
/// - `app!(config, allocator: Type = value)` does the same over the app's own allocator. `value` is
///   a constant expression.
/// - `app!(config, zero_on_free = off)` installs no allocator and zeroes nothing.
///
/// An app that declares a `#[global_allocator]` itself needs the third form. The other two install
/// one, and a program can have only one.
///
/// # Turning the zeroing off
///
/// With `zero_on_free = off` a freed block keeps its bytes until something overwrites them. A
/// password or a key that was in a heap buffer can then be read from a memory dump, or through a
/// bug that reads freed memory. The host logs `zero_on_free=off` at start.
///
/// This form needs a reason in the `framebind-app.toml` beside the app's `Cargo.toml`, or the build
/// fails:
///
/// ```toml
/// security.off.zero-on-free = "<reason>"
/// ```
///
/// [`require_zero_on_free_reason`] describes the line.
///
/// ```no_run
/// framebind_desktop::app!(
///     || framebind_desktop::AppConfig::new(framebind_gallery::gallery),
///     zero_on_free = off,
/// );
/// ```
///
/// # The window's title and app id
///
/// `framebind build` and `framebind run` take both from `framebind-desktop.properties` and pass
/// them to the compiler as `FRAMEBIND_DESKTOP_TITLE` and `FRAMEBIND_DESKTOP_APP_ID`. A bad value,
/// or one without the other, fails the build. [`AppConfig::with_window_identity`] wins over them.
///
/// A plain `cargo build` sets neither. The window is then named after the program's file, and the
/// app has no folders of its own (`framebind_core::app_folders`) and posts no notifications on
/// Windows.
#[macro_export]
macro_rules! app {
    (@main $config:expr, $choice:expr) => {
        // Read in the app's crate, so its build tracks the variables.
        $crate::__app_main!(
            $config,
            $choice,
            ::core::option_env!($crate::__title_variable!()),
            ::core::option_env!($crate::__app_id_variable!()),
        );
    };
    ($config:expr $(,)?) => {
        $crate::app!($config, allocator: ::std::alloc::System = ::std::alloc::System);
    };
    ($config:expr, allocator: $inner:ty = $value:expr $(,)?) => {
        // A library must not choose the allocator of a process, so the static is in the app's
        // crate.
        #[global_allocator]
        static __FRAMEBIND_ALLOCATOR: $crate::ZeroOnFree<$inner> = $crate::ZeroOnFree::new($value);
        $crate::app!(@main $config, $crate::ZeroOnFreeChoice::On);
    };
    ($config:expr, zero_on_free = off $(,)?) => {
        // `CARGO_MANIFEST_DIR` is the folder of the app, where this expands.
        $crate::__app_zero_on_free_off!(
            $config,
            ::core::include_str!(::core::concat!(
                ::core::env!("CARGO_MANIFEST_DIR"),
                "/framebind-app.toml"
            )),
        );
    };
    ($($other:tt)*) => {
        ::core::compile_error!(
            "framebind_desktop::app! takes `app!(config)` (freed memory zeroed), \
             `app!(config, allocator: Type = value)` (the app's allocator, freed memory zeroed) \
             or `app!(config, zero_on_free = off)` (freed memory not zeroed; needs the reason \
             line in framebind-app.toml)"
        );
    };
}

/// The `zero_on_free = off` form of [`app!`] with the manifest's text as an argument, for tests. An
/// app calls [`app!`], not this.
///
/// ```compile_fail,E0080
/// framebind_desktop::__app_zero_on_free_off!(
///     || framebind_desktop::AppConfig::new(framebind_gallery::gallery),
///     "security.off.zero-on-free = \"\"\n",
/// );
/// ```
///
/// ```
/// framebind_desktop::__app_zero_on_free_off!(
///     || framebind_desktop::AppConfig::new(framebind_gallery::gallery),
///     "security.off.zero-on-free = \"a test fixture\"\n",
/// );
/// assert_eq!(FRAMEBIND_ZERO_ON_FREE, framebind_desktop::ZeroOnFreeChoice::Off);
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! __app_zero_on_free_off {
    ($config:expr, $manifest:expr $(,)?) => {
        const _: () = $crate::require_zero_on_free_reason($manifest);
        $crate::app!(@main $config, $crate::ZeroOnFreeChoice::Off);
    };
}

/// The variable with the window's title. A macro, so [`app!`] and its error messages share one
/// name. An app calls [`app!`], not this.
#[doc(hidden)]
#[macro_export]
macro_rules! __title_variable {
    () => {
        "FRAMEBIND_DESKTOP_TITLE"
    };
}

/// The variable with the app id, as [`__title_variable!`].
#[doc(hidden)]
#[macro_export]
macro_rules! __app_id_variable {
    () => {
        "FRAMEBIND_DESKTOP_APP_ID"
    };
}

/// What every form of [`app!`] writes, with the title and the app id as arguments, for tests. An
/// app calls [`app!`], not this.
///
/// ```compile_fail,E0080
/// framebind_desktop::__app_main!(
///     || framebind_desktop::AppConfig::new(framebind_gallery::gallery),
///     framebind_desktop::ZeroOnFreeChoice::On,
///     Some("Notes & Keys"),
///     Some("dev.example.notes"),
/// );
/// ```
///
/// ```
/// framebind_desktop::__app_main!(
///     || framebind_desktop::AppConfig::new(framebind_gallery::gallery),
///     framebind_desktop::ZeroOnFreeChoice::On,
///     Some("Notes and Keys"),
///     Some("dev.example.notes"),
/// );
/// let identity = __framebind_desktop_app().window_identity().expect("both variables set");
/// assert_eq!(identity.title(), "Notes and Keys");
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! __app_main {
    ($config:expr, $choice:expr, $title:expr, $app_id:expr $(,)?) => {
        /// What this crate's `framebind_desktop::app!` line chose. It does not tell which allocator
        /// the process runs.
        pub const FRAMEBIND_ZERO_ON_FREE: $crate::ZeroOnFreeChoice = $choice;

        /// The window's title and app id from the build's variables.
        const FRAMEBIND_WINDOW_IDENTITY: ::core::option::Option<$crate::WindowIdentity> =
            $crate::__declared_identity($title, $app_id);
        // Evaluated even when unused, so a bad value always fails the build.
        const _: ::core::option::Option<$crate::WindowIdentity> = FRAMEBIND_WINDOW_IDENTITY;

        /// The app's config, for the host.
        fn __framebind_desktop_app() -> $crate::AppConfig {
            ($config)().__with_declared_identity(FRAMEBIND_WINDOW_IDENTITY)
        }

        fn main() {
            ::std::process::exit($crate::run(__framebind_desktop_app, FRAMEBIND_ZERO_ON_FREE));
        }
    };
}
