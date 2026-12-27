//! The window's title and app id an app may name ([`WindowIdentity`]), and their checks.
//!
//! Both values reach the compositor or the OS (the Wayland toplevel's title and app id, the
//! Windows window's title and process's app id), and the app id names the app's own folders, so the
//! host checks them at start as input it does not trust. The checks are `const fn`s, so `framebind_desktop::app!` runs the same ones at compile time.

use std::fmt;

/// The longest window title, in bytes: the limit of the label `framebind create --name` takes.
pub const MAX_WINDOW_TITLE_BYTES: usize = 50;

/// The longest app id, in bytes: with `.desktop` behind it, a file name of 255 bytes, the longest a
/// Linux file system takes. A desktop knows a Linux app by its `.desktop` file's name.
pub const MAX_APP_ID_BYTES: usize = 247;

/// The shortest app id, in bytes: two one-letter segments and their dot. The segment rule of
/// [`WindowIdentity::is_app_id`] implies it, so no length check of its own refuses a shorter id.
pub const MIN_APP_ID_BYTES: usize = 3;

/// The fixed line a desktop host writes when it refuses the app's identity. It names no value.
pub(crate) const BAD_WINDOW_IDENTITY_LINE: &str = "start_error=BadWindowIdentity";

/// The title the desktop hosts give the app's window, and the app id: the Linux host gives it to
/// the window in place of the program's file name, the Windows host to the process (an id of at
/// most 128 characters, which notifications and the taskbar go by), and on both it names the app's
/// own folders ([`app_folders`](framebind_core::app_folders)). Set it with
/// [`AppConfig::with_window_identity`](super::AppConfig::with_window_identity); a desktop app
/// built by `framebind build` gets it from `framebind-desktop.properties` through `app!`.
///
/// The title is 1 to [`MAX_WINDOW_TITLE_BYTES`] printable ASCII characters (letters, digits,
/// punctuation and the space), with none of `<`, `>`, `&`, `"`, `'` and `\`, not starting with
/// `@`, `?` or a space and not ending with a space ([`WindowIdentity::is_title`]). The app id
/// is reverse-domain: [`MIN_APP_ID_BYTES`] to [`MAX_APP_ID_BYTES`] bytes of ASCII letters,
/// digits, `_` and `.`, in at least two segments split by `.`, each starting with a letter
/// ([`WindowIdentity::is_app_id`]). [`new`](WindowIdentity::new) takes any text; the host
/// checks it at start and refuses a bad one with the fixed line `start_error=BadWindowIdentity`.
///
/// `Debug` prints the lengths of the two values, never the values.
///
/// ```
/// use framebind_host::app_config::WindowIdentity;
///
/// let identity = WindowIdentity::new("Framebind Gallery", "dev.framebind.gallery");
/// assert!(identity.is_valid());
/// assert!(!WindowIdentity::new("A & B", "dev.framebind.gallery").is_valid());
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct WindowIdentity {
    title: &'static str,
    app_id: &'static str,
}

impl WindowIdentity {
    /// The identity with this `title` and `app_id`, unchecked: the host checks it at start, and
    /// [`is_valid`](WindowIdentity::is_valid) checks it here.
    pub const fn new(title: &'static str, app_id: &'static str) -> WindowIdentity {
        WindowIdentity { title, app_id }
    }

    /// The window's title.
    pub const fn title(&self) -> &'static str {
        self.title
    }

    /// The app id.
    pub const fn app_id(&self) -> &'static str {
        self.app_id
    }

    /// Whether both values pass their checks ([`is_title`](WindowIdentity::is_title),
    /// [`is_app_id`](WindowIdentity::is_app_id)).
    pub const fn is_valid(&self) -> bool {
        WindowIdentity::is_title(self.title) && WindowIdentity::is_app_id(self.app_id)
    }

    /// Whether `title` is a window title the hosts set: 1 to [`MAX_WINDOW_TITLE_BYTES`] bytes
    /// of `' '` to `'~'`, none of `<>&"'\`, not starting with `@`, `?` or a space, not ending
    /// with a space.
    pub const fn is_title(title: &str) -> bool {
        let bytes = title.as_bytes();
        if bytes.is_empty() || bytes.len() > MAX_WINDOW_TITLE_BYTES {
            return false;
        }
        if matches!(bytes[0], b'@' | b'?' | b' ') || bytes[bytes.len() - 1] == b' ' {
            return false;
        }
        let mut at = 0;
        while at < bytes.len() {
            let byte = bytes[at];
            let printable = matches!(byte, b' '..=b'~');
            if !printable || matches!(byte, b'<' | b'>' | b'&' | b'"' | b'\'' | b'\\') {
                return false;
            }
            at += 1;
        }
        true
    }

    /// Whether `app_id` is an app id the desktop hosts take: [`MIN_APP_ID_BYTES`] to
    /// [`MAX_APP_ID_BYTES`] bytes of ASCII letters, digits, `_` and `.`, at least two segments
    /// split by `.`, each starting with a letter (so none is empty).
    pub const fn is_app_id(app_id: &str) -> bool {
        let bytes = app_id.as_bytes();
        if bytes.len() > MAX_APP_ID_BYTES {
            return false;
        }
        let (mut at, mut segments, mut segment_start) = (0, 1, true);
        while at < bytes.len() {
            let byte = bytes[at];
            if segment_start {
                if !byte.is_ascii_alphabetic() {
                    return false;
                }
                segment_start = false;
            } else if byte == b'.' {
                segments += 1;
                segment_start = true;
            } else if !byte.is_ascii_alphanumeric() && byte != b'_' {
                return false;
            }
            at += 1;
        }
        // A trailing `.` leaves an empty last segment.
        !segment_start && segments >= 2
    }
}

impl fmt::Debug for WindowIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowIdentity")
            .field("title_len", &self.title.len())
            .field("app_id_len", &self.app_id.len())
            .finish()
    }
}

#[cfg(test)]
mod tests;
