//! The window title and the app id that an app can set. The host checks both at the start, since
//! they reach the OS and the id names folders. The checks are `const fn`, so that
//! `framebind_desktop::app!` can run them at compile time.

use std::fmt;

/// The longest window title, in bytes. `framebind create --name` has the same limit.
pub const MAX_WINDOW_TITLE_BYTES: usize = 50;

/// The longest app id, in bytes. With `.desktop` it makes a file name of 255 bytes, the limit on
/// Linux.
pub const MAX_APP_ID_BYTES: usize = 247;

/// The shortest app id, in bytes: two one-letter parts and a dot. [`WindowIdentity::is_app_id`]
/// implies it.
pub const MIN_APP_ID_BYTES: usize = 3;

/// Logged when a desktop host refuses the app's identity.
pub(crate) const BAD_WINDOW_IDENTITY_LINE: &str = "start_error=BadWindowIdentity";

/// The window title and the app id on desktops.
///
/// On Linux the app id is the window's, on Windows the process's, which the taskbar and
/// notifications use (at most 128 characters). On both it names the app's own folders
/// ([`app_folders`](framebind_core::app_folders)). Set it with
/// [`AppConfig::with_window_identity`](super::AppConfig::with_window_identity). `framebind build`
/// sets it from `framebind-desktop.properties`.
///
/// [`new`](WindowIdentity::new) takes any text. The host refuses an invalid one at the start with
/// the log line `start_error=BadWindowIdentity`. See [`is_title`](WindowIdentity::is_title) and
/// [`is_app_id`](WindowIdentity::is_app_id) for the rules. `Debug` prints lengths only.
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
    /// An identity that is not checked yet. See [`is_valid`](WindowIdentity::is_valid).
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

    /// Whether both values are valid.
    pub const fn is_valid(&self) -> bool {
        WindowIdentity::is_title(self.title) && WindowIdentity::is_app_id(self.app_id)
    }

    /// Whether `title` is valid: 1 to [`MAX_WINDOW_TITLE_BYTES`] printable ASCII characters, none
    /// of `<>&"'\`, not starting with `@`, `?` or a space, and not ending with a space.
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

    /// Whether `app_id` is valid: at least two parts separated by `.`, each of ASCII letters,
    /// digits and `_` and starting with a letter, at most [`MAX_APP_ID_BYTES`] bytes in all.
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
        // A trailing `.` leaves an empty last part.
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
