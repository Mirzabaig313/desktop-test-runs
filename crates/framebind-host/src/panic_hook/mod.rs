//! The host's panic hook: one log line with the panic's file name and line, and nothing else. The
//! platform's sink writes it (Android's to logcat, the Apple host's to the shell's log callback).
//!
//! The standard library's hook prints the panic's message, and a message can quote user data:
//! a `str` slicing panic prints the character it landed inside. This hook reads only
//! `PanicHookInfo::location`. It never reads the payload, the message (the `Display` of the
//! info) or the thread's name. It prints the file's name, with its folder for a `mod.rs` file
//! (`panic_at=app/mod.rs:42`), never the full path, since a path from the build machine holds a
//! home folder.
//!
//! A library that sets a hook sets a process global, so only the host does: the platform's create
//! entry (Android's `nativeCreate`, the Apple `framebind_host_create`) installs it once, first,
//! before the app is built, and the framework's library crates set none. `set_hook` replaces the
//! hook that is set and chains to none, so an app hook set before the create entry is replaced
//! by this one, and an app hook set after it replaces this one; the app owns rule 7 for what its
//! own hook prints. Tests do not install it, since it would hide the messages of failing tests.
//!
//! What this hook does not change: the standard library has already formatted the message into
//! the panic's payload before any hook runs, so the payload is freed by `drop_panic_payload`
//! and its bytes are wiped by `ZeroOnFree`. An app built with `panic = "abort"` has the
//! message copied to `android_set_abort_message` on Android, which a tombstone prints; an app
//! keeps `panic = "unwind"`.
//!
//! A fatal hook that ends the session after a caught UI-thread panic is a separate mechanism, run
//! by the host after `guarded` catches the panic, and it does not replace this hook. The
//! location is gone by then, so a fatal hook that needs it takes it while the panic starts: its
//! own sink, handed to [`hook`], stores the [`PanicLine`]. [`panic_line`] is the one place that
//! formats the line.

use std::ffi::CStr;
use std::fmt;
use std::panic::{self, PanicHookInfo};
use std::sync::Once;

/// The longest line the hook writes: it formats into a buffer of this size (and one byte for the
/// NUL that ends it) on the stack, and allocates nothing. A file name (the folder, for a `mod.rs`
/// file) that does not fit is cut at a character boundary; the line number is always kept whole.
pub const MAX_LINE_BYTES: usize = 96;

const PREFIX: &str = "panic_at=";

/// The file name that says nothing of its module, so the line adds its folder.
const MOD_FILE: &str = "mod.rs";

/// The line for a panic that has no location, which the standard library does not produce today.
const UNKNOWN_LINE: &str = "panic_at=unknown";
const UNKNOWN_C_LINE: &CStr = c"panic_at=unknown";

/// A `:` and the ten digits of the largest `u32`.
const LINE_NUMBER_BYTES: usize = 11;

/// What the hook hands its sink for each panic.
pub type Sink = fn(&PanicLine);

/// The text `panic_at=<file name>:<line>` in a fixed buffer (`panic_at=<folder>/mod.rs:<line>` for
/// a `mod.rs` file). The byte after the text is always zero, so the line is also a C string.
pub struct PanicLine {
    bytes: [u8; MAX_LINE_BYTES + 1],
    len: usize,
}

impl PanicLine {
    /// The line as text; the tests read it, and the host uses the C string.
    #[cfg(test)]
    pub fn as_str(&self) -> &str {
        // Only whole `&str`s and ASCII digits are written, so the bytes are valid text; the
        // fixed line stands in for a state that cannot be reached.
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or(UNKNOWN_LINE)
    }

    /// The line as a C string, for `__android_log_write`, with no copy. A name with a NUL byte in
    /// it, which no path of ours has, gives the fixed unknown line.
    pub fn as_c_str(&self) -> &CStr {
        // Writes stop below `MAX_LINE_BYTES`, so `bytes[len]` is still the zero it started as.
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

/// The line for a panic at `location` (a file path and a line number), or the fixed unknown
/// line when there is none. Allocates nothing.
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
    // The prefix, the cut parts and the number fit the buffer by construction, so no write fails;
    // a failed one would leave a shorter line, never one with the message in it.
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

/// The file name of `path` (the piece after the last `/` or `\`) and, when that name is
/// `mod.rs` and a folder comes before it, the folder's name. Every other piece of the path is
/// left unread.
fn folder_and_name(path: &str) -> (Option<&str>, &str) {
    let mut pieces = path.rsplit(['/', '\\']);
    let name = pieces.next().unwrap_or(path);
    if name != MOD_FILE {
        return (None, name);
    }
    (pieces.next().filter(|folder| !folder.is_empty()), name)
}

fn unknown_line(mut line: PanicLine) -> PanicLine {
    // The fixed text is shorter than the buffer.
    let _ = fmt::Write::write_str(&mut line, UNKNOWN_LINE);
    line
}

/// `name` cut to at most `max_bytes` bytes, at a character boundary.
fn cut_to_fit(name: &str, max_bytes: usize) -> &str {
    let mut end = name.len().min(max_bytes);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

/// The hook: it hands `sink` the location line of each panic. `sink` runs on the panicking
/// thread, inside the panic, so it must not panic or wait on the thread's own locks.
pub fn hook(sink: Sink) -> impl Fn(&PanicHookInfo<'_>) + Send + Sync + 'static {
    move |info| {
        let location = info.location().map(|at| (at.file(), at.line()));
        sink(&panic_line(location));
    }
}

/// Sets [`hook`] as the process's panic hook the first time `once` runs; later calls change
/// nothing, so the first sink stays.
pub fn install_in(once: &Once, sink: Sink) {
    once.call_once(|| panic::set_hook(Box::new(hook(sink))));
}

#[cfg(test)]
mod tests;
