//! Logs a panic as one line with its file name and line number.
//!
//! A panic message can quote user data, so the hook never reads the payload, the message or the
//! thread's name. It logs `panic_at=app/mod.rs:42`, with the folder for `mod.rs` files only, since
//! a full path can contain a home folder.
//!
//! The platform's create entry installs it before the app is built. An app that sets its own hook
//! afterwards replaces it and is responsible for what that prints. Tests do not install it.
//!
//! With `panic = "abort"` Android would copy the message into the tombstone, so apps keep `panic =
//! "unwind"`.

use std::ffi::CStr;
use std::fmt;
use std::panic::{self, PanicHookInfo};
use std::sync::Once;

/// The longest line, in bytes. The hook formats on the stack and allocates nothing. A long file
/// name is cut, the line number never.
pub const MAX_LINE_BYTES: usize = 96;

const PREFIX: &str = "panic_at=";

/// Says nothing without its folder.
const MOD_FILE: &str = "mod.rs";

const UNKNOWN_LINE: &str = "panic_at=unknown";
const UNKNOWN_C_LINE: &CStr = c"panic_at=unknown";

/// A `:` and the ten digits of the largest `u32`.
const LINE_NUMBER_BYTES: usize = 11;

/// Receives the line of each panic.
pub type Sink = fn(&PanicLine);

/// The text `panic_at=<file name>:<line>` in a fixed buffer, followed by a zero byte.
pub struct PanicLine {
    bytes: [u8; MAX_LINE_BYTES + 1],
    len: usize,
}

impl PanicLine {
    #[cfg(test)]
    pub fn as_str(&self) -> &str {
        // Only whole `&str`s and digits are written, so this is always valid UTF-8.
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or(UNKNOWN_LINE)
    }

    /// The line as a C string, without a copy. A name with a NUL byte gives the line for an unknown
    /// place.
    pub fn as_c_str(&self) -> &CStr {
        // Writes stop below `MAX_LINE_BYTES`, so `bytes[len]` is still zero.
        CStr::from_bytes_with_nul(&self.bytes[..=self.len]).unwrap_or(UNKNOWN_C_LINE)
    }
}

impl fmt::Write for PanicLine {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        if end > MAX_LINE_BYTES {
            return Err(fmt::Error);
        }
        let room = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
        room.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// The line for a panic at `location`, a path and a line number. Allocates nothing.
pub fn panic_line(location: Option<(&str, u32)>) -> PanicLine {
    let mut line = PanicLine {
        bytes: [0; MAX_LINE_BYTES + 1],
        len: 0,
    };
    let Some((path, number)) = location else {
        return unknown_line(line);
    };
    let (folder, name) = folder_and_name(path);
    let room = MAX_LINE_BYTES - PREFIX.len() - LINE_NUMBER_BYTES;
    // Everything fits by construction. A failed write would only shorten the line.
    let _ = match folder {
        Some(folder) => {
            let folder = cut_to_fit(folder, room - name.len() - "/".len());
            fmt::Write::write_fmt(&mut line, format_args!("{PREFIX}{folder}/{name}:{number}"))
        }
        None => {
            let name = cut_to_fit(name, room);
            fmt::Write::write_fmt(&mut line, format_args!("{PREFIX}{name}:{number}"))
        }
    };
    line
}

/// The file name of `path`, and its folder if the name is `mod.rs`.
fn folder_and_name(path: &str) -> (Option<&str>, &str) {
    let mut pieces = path.rsplit(['/', '\\']);
    let name = pieces.next().unwrap_or(path);
    if name != MOD_FILE {
        return (None, name);
    }
    (pieces.next().filter(|folder| !folder.is_empty()), name)
}

fn unknown_line(mut line: PanicLine) -> PanicLine {
    // Shorter than the buffer.
    let _ = fmt::Write::write_str(&mut line, UNKNOWN_LINE);
    line
}

fn cut_to_fit(name: &str, max_bytes: usize) -> &str {
    let mut end = name.len().min(max_bytes);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

/// The hook. `sink` runs inside the panic, so it must not panic or take locks that the thread may
/// hold.
pub fn hook(sink: Sink) -> impl Fn(&PanicHookInfo<'_>) + Send + Sync + 'static {
    move |info| {
        let location = info.location().map(|at| (at.file(), at.line()));
        sink(&panic_line(location));
    }
}

/// Installs [`hook`] for the process. Only the first call with `once` has an effect.
pub fn install_in(once: &Once, sink: Sink) {
    once.call_once(|| panic::set_hook(Box::new(hook(sink))));
}

#[cfg(test)]
mod tests;
