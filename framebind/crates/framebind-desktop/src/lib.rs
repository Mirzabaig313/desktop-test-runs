//! The desktop facade: one [`app!`] line makes an app for Windows and Linux.
//!
//! On a desktop an app is a binary crate. Its `src/main.rs` holds one `framebind_desktop::app!`
//! line, which installs the global allocator and writes `fn main`, and `fn main` calls [`run`]:
//! the Windows host's (`framebind-windows`) on Windows, the Linux host's (`framebind-linux`) on
//! Linux. This crate holds no platform code: its manifest names the host crate of the target
//! being built. On any other target [`run`] is this crate's own, which starts nothing and
//! returns [`UNSUPPORTED_PLATFORM_EXIT_CODE`], so an app still builds there.
//!
//! The checks here run at compile time in `app!`'s expansion: [`require_zero_on_free_reason`],
//! which its `zero_on_free = off` form runs on the app's `framebind-app.toml`, and the check of
//! the window title and app id it reads from `FRAMEBIND_DESKTOP_TITLE` and
//! `FRAMEBIND_DESKTOP_APP_ID`.
//!
//! The default feature `pictures` brings the decoder of picture files: PNG, JPEG, WebP and the
//! first frame of a GIF. An app that shows none leaves it out with `default-features = false`; a
//! picture file is then `ImageError::Unavailable`.

#![forbid(unsafe_code)]

/// The screens Framebind's own lab opens an app on,
/// [outside the version promise](framebind_host#what-is-promised), and part of a build with the crate's
/// `lab` feature only.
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

/// A target with no desktop host: starts nothing, writes the fixed line
/// `start_error=UnsupportedPlatform` to standard error, and returns
/// [`UNSUPPORTED_PLATFORM_EXIT_CODE`]. The Windows and Linux hosts' `run` take the same arguments:
/// the function an `app!` line wrote and the line's choice.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn run(_config: fn() -> AppConfig, _choice: ZeroOnFreeChoice) -> i32 {
    framebind_host::app_config::write_stderr_line(
        framebind_host::app_config::UNSUPPORTED_PLATFORM_LINE,
    );
    UNSUPPORTED_PLATFORM_EXIT_CODE
}

/// The key of `framebind-app.toml` that acknowledges `app!(.., zero_on_free = off)`.
const ZERO_ON_FREE_KEY: &[u8] = b"security.off.zero-on-free";

/// The UTF-8 byte order mark a file may start with, which TOML allows and skips.
const BYTE_ORDER_MARK: &[u8] = "\u{FEFF}".as_bytes();

/// The longest reason the `security.off.zero-on-free` line gives, in characters: the same limit
/// as the Android manifest's `security.off.*` reasons (`MAX_SECURITY_REASON` in the Gradle
/// plugin's `ManifestValidator`).
///
/// For [`app!`] only, [outside the version promise](framebind_host#what-is-promised).
pub const MAX_ZERO_ON_FREE_REASON_CHARS: usize = 512;

/// The compile-time check of `app!(.., zero_on_free = off)`: `text` is the app's
/// `framebind-app.toml`, and it must hold the acknowledgement line
///
/// ```toml
/// security.off.zero-on-free = "<reason>"
/// ```
///
/// once, before any `[table]` header, the key at the line's start (spaces and tabs may come
/// first), the reason a TOML basic string of 1 to [`MAX_ZERO_ON_FREE_REASON_CHARS`] characters
/// with a character other than a space, no `\`, no `"` and no control character, and nothing
/// after it on the line but spaces, tabs and a `#` comment. The file may start with a byte order
/// mark. The lines before it are blank lines, comments and one-line `key = value` lines, none of
/// them opening a multi-line string (`"""` or `'''`), array or inline table (more `[` or `{`
/// than `]` or `}`): the check reads lines, not TOML, so it refuses what it cannot read for
/// certain; on the file's first line the acknowledgement meets these rules. Any other file panics with a fixed message that names the file and the key,
/// never the file's text: in `app!`'s `const` item that panic is a compile error.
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
/// When `text` holds no such line.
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

/// Whether `text` holds the line [`require_zero_on_free_reason`] asks for.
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
            // A table header: every key after it belongs to that table.
            return found;
        }
        if names_the_key(bytes, first, end) {
            // The key once, with a reason: a second definition, or one of another form, would
            // be a different file in TOML's reading than in this one.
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

/// Whether the line `bytes[first..end]` (its leading blanks skipped) defines the key: it starts
/// with it, and no bare-key character follows (`security.off.zero-on-free-x` is another key,
/// `security.off.zero-on-free.x` makes it a table).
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

/// Whether the line `bytes[first..end]` (its leading blanks skipped) is blank, a comment, or a
/// `key = value` line that opens no multi-line string, array or inline table, so the next line
/// is a line of its own.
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

/// Whether `bytes[at..end]` opens more `[` or `{` than it closes, so its value (an array, or an
/// inline table in TOML 1.1) goes on past the line. A bracket inside a string counts too, which
/// refuses a few one-line values TOML reads: the check fails closed.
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

/// Whether `bytes[at..end]` holds `byte`.
const fn holds_byte(bytes: &[u8], mut at: usize, end: usize, byte: u8) -> bool {
    while at < end {
        if bytes[at] == byte {
            return true;
        }
        at += 1;
    }
    false
}

/// Whether `bytes[at..end]` holds `"""` or `'''`, which open or close a multi-line string.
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

/// The index of the `\n` that ends the line starting at `start`, or the text's length.
const fn line_end(bytes: &[u8], start: usize) -> usize {
    let mut at = start;
    while at < bytes.len() && bytes[at] != b'\n' {
        at += 1;
    }
    at
}

/// The first index from `at` that is not a space or a tab, at most `end`.
const fn skip_blanks(bytes: &[u8], mut at: usize, end: usize) -> usize {
    while at < end && (bytes[at] == b' ' || bytes[at] == b'\t') {
        at += 1;
    }
    at
}

/// Whether the line `bytes[first..end]` (its leading blanks skipped) is the key, `=` and a
/// reason, with nothing after the reason but blanks, a `\r` and a comment.
const fn is_reason_line(bytes: &[u8], first: usize, end: usize) -> bool {
    let Some(after_key) = after_prefix(bytes, first, end, ZERO_ON_FREE_KEY) else {
        return false;
    };
    let equals = skip_blanks(bytes, after_key, end);
    if equals >= end || bytes[equals] != b'=' {
        // A longer key (`security.off.zero-on-free-x`) or no value.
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

/// The index after `key` when `bytes[at..end]` starts with it.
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

/// The index of the `"` that closes a reason starting at `start`, when the reason is 1 to
/// [`MAX_ZERO_ON_FREE_REASON_CHARS`] characters with one that is not a space, and holds no `\`
/// and no control character (C0, DEL or C1).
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
        // UTF-8 continuation bytes are part of the character before them.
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

/// The window identity an `app!` line read at compile time from `FRAMEBIND_DESKTOP_TITLE`
/// (`title`) and `FRAMEBIND_DESKTOP_APP_ID` (`app_id`), which `framebind build` and
/// `framebind run` set from `framebind-desktop.properties`: `None` when neither is set, the
/// identity when both are and pass [`WindowIdentity`]'s checks. In `app!`'s `const` item a
/// panic is a compile error with a fixed message that names the variable, never its value.
/// `app!` calls it; an app writes [`app!`], never this.
///
/// # Panics
/// When only one is set, or a set value fails its check.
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

/// Declares the app the desktop host runs, writes its `fn main`, and by default installs
/// [`ZeroOnFree`] as its global allocator. Use it once, in the app's `src/main.rs`, which holds
/// no `fn main` of its own. It has three forms, the same as `framebind_android::app!` and
/// `framebind_apple::app!`.
///
/// **Default: freed memory is zeroed.** `app!(config)` installs `ZeroOnFree::system()`, so every
/// block Rust frees through the global allocator is zeroed before the system allocator gets it
/// back (what that does not cover is listed on [`ZeroOnFree`]):
///
/// ```no_run
/// framebind_desktop::app!(|| framebind_desktop::AppConfig::new(framebind_gallery::gallery));
/// ```
///
/// **The app's own allocator, still zeroed.** `app!(config, allocator: Type = value)` names an
/// allocator (its type and a constant expression that makes it), and `app!` installs
/// `ZeroOnFree::new(value)` over it.
///
/// **Opt-out: freed memory is not zeroed.** `app!(config, zero_on_free = off)` installs no
/// allocator. The app then runs on the system allocator, or on one it declares itself with
/// `#[global_allocator]`. What the app gives up: every heap block keeps its bytes after it is
/// freed, until something else writes over them, so a password or a key that passed through
/// any heap buffer can still be read from the process's memory by a memory dump or a bug that
/// reads freed memory. The host logs `zero_on_free=off` at start. The form needs the line
/// `security.off.zero-on-free = "<reason>"` in `framebind-app.toml` beside the app's
/// `Cargo.toml` ([`require_zero_on_free_reason`] gives the form): the expansion reads that file
/// with `include_str!`, so the build fails without the file, and the check fails it without the
/// line, with error E0080 (a panic in const evaluation) and the check's fixed message. This
/// crate's own `framebind-app.toml`, a test fixture, holds the line, so the form builds here:
///
/// ```no_run
/// framebind_desktop::app!(
///     || framebind_desktop::AppConfig::new(framebind_gallery::gallery),
///     zero_on_free = off,
/// );
/// ```
///
/// The default form beside an allocator of the app's own fails to build, with rustc's error
/// that a binary cannot define more than one global allocator.
///
/// What it expands to: the constant `FRAMEBIND_ZERO_ON_FREE` (the line's choice), the constant
/// `FRAMEBIND_WINDOW_IDENTITY` (the checked variables) and a `const` item that evaluates it,
/// the function `__framebind_desktop_app` that calls `config` and gives the config that
/// identity when it has none, `fn main`, which exits the process with [`run`]'s code, and, in
/// the first two forms, the `#[global_allocator]` static `__FRAMEBIND_ALLOCATOR`; in the third,
/// a `const` item that runs [`require_zero_on_free_reason`]. None of it is `unsafe`.
///
/// **The window's title and app id.** Every form reads the compile-time variables
/// `FRAMEBIND_DESKTOP_TITLE` and `FRAMEBIND_DESKTOP_APP_ID` with `option_env!`, where the line
/// is written. `framebind build` and `framebind run` set both from `framebind-desktop.properties`,
/// and the config the line hands the host gets them as its [`WindowIdentity`], unless the app
/// set one itself with [`AppConfig::with_window_identity`]. A `const` item checks them with the
/// host's rules, so a bad value, or one variable set without the other, fails the build (error
/// E0080) with a fixed message that names the variable, never its value. With neither set (a
/// plain `cargo build`), the config has no identity: the host names the window after the
/// program's file, and the app has no folders of its own (`framebind_core::app_folders`) and posts
/// no notification on Windows.
///
/// A crate with no `app!` line has no `fn main`, and rustc's own error says so.
#[macro_export]
macro_rules! app {
    (@main $config:expr, $choice:expr) => {
        // Read here, in the app's crate, so the app's build sees the variables.
        $crate::__app_main!(
            $config,
            $choice,
            ::core::option_env!($crate::__title_variable!()),
            ::core::option_env!($crate::__app_id_variable!()),
        );
    };
    ($config:expr $(,)?) => {
        // The default is the `allocator:` form over the system allocator, so one expansion
        // installs every `ZeroOnFree`.
        $crate::app!($config, allocator: ::std::alloc::System = ::std::alloc::System);
    };
    ($config:expr, allocator: $inner:ty = $value:expr $(,)?) => {
        // The app's allocator (or the system's) under `ZeroOnFree`: it allocates and frees
        // every block, and `ZeroOnFree` zeroes each block before passing its free on. A library
        // must not choose the process's allocator, so the static is emitted here, in the app's
        // own crate, which is the binary; a second global allocator in it is a build error.
        #[global_allocator]
        static __FRAMEBIND_ALLOCATOR: $crate::ZeroOnFree<$inner> = $crate::ZeroOnFree::new($value);
        $crate::app!(@main $config, $crate::ZeroOnFreeChoice::On);
    };
    ($config:expr, zero_on_free = off $(,)?) => {
        // No allocator: the app opted out of zeroing on free, and its manifest says why. The
        // file is read where the line is written (`CARGO_MANIFEST_DIR` is the app's folder), on
        // every build, check, run and test.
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

/// The expansion of `app!(config, zero_on_free = off)` with the text of `framebind-app.toml`
/// given, so a test compiles the whole form, the `$crate` paths included, against a manifest
/// text of its own. An app writes [`app!`], never this.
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

/// The name of the compile-time variable that holds the window's title, which `framebind build`
/// and `framebind run` set: the one place it is written, so `app!`'s read and its check's
/// messages cannot differ. An app writes [`app!`], never this.
#[doc(hidden)]
#[macro_export]
macro_rules! __title_variable {
    () => {
        "FRAMEBIND_DESKTOP_TITLE"
    };
}

/// The name of the compile-time variable that holds the app id, as [`__title_variable!`] is
/// the title's.
#[doc(hidden)]
#[macro_export]
macro_rules! __app_id_variable {
    () => {
        "FRAMEBIND_DESKTOP_APP_ID"
    };
}

/// The items every form of [`app!`] writes, with the two identity variables' values given, so a
/// test compiles the expansion with values of its own. An app writes [`app!`], never this.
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
        /// Which allocator this crate's `framebind_desktop::app!` line installed. It reports
        /// what the line wrote, not which allocator the process runs.
        pub const FRAMEBIND_ZERO_ON_FREE: $crate::ZeroOnFreeChoice = $choice;

        /// The window's title and app id this crate's `app!` line read when it was built.
        const FRAMEBIND_WINDOW_IDENTITY: ::core::option::Option<$crate::WindowIdentity> =
            $crate::__declared_identity($title, $app_id);
        // Evaluated on every build, used or not, so a bad value always fails it.
        const _: ::core::option::Option<$crate::WindowIdentity> = FRAMEBIND_WINDOW_IDENTITY;

        /// The app's config, for the host (see `framebind_desktop::app!`).
        fn __framebind_desktop_app() -> $crate::AppConfig {
            ($config)().__with_declared_identity(FRAMEBIND_WINDOW_IDENTITY)
        }

        fn main() {
            ::std::process::exit($crate::run(__framebind_desktop_app, FRAMEBIND_ZERO_ON_FREE));
        }
    };
}
