//! The one place the tool writes its own text. `print!` and `eprintln!` panic when a write fails
//! (`framebind --help | true` closes the pipe first), and a panic exits 101, outside the tool's
//! exit codes, so every line goes through these functions instead.

use std::io::{self, ErrorKind, Write};

use crate::exit::Failure;

/// Writes `text` to standard output. A broken pipe means the reader chose to stop: the run ends
/// with exit 0 and prints nothing more. Any other write error is a failed step (exit 1).
pub(crate) fn write_out(text: &str) -> Result<(), Failure> {
    write_to(&mut io::stdout().lock(), text)
}

fn write_to(writer: &mut impl Write, text: &str) -> Result<(), Failure> {
    match writer
        .write_all(text.as_bytes())
        .and_then(|()| writer.flush())
    {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Err(Failure::output_closed()),
        Err(_) => Err(Failure::step_failed("standard output cannot be written")),
    }
}

/// Writes `text` to standard error, once. A failed write is dropped: there is no place left to
/// report it, and the exit code still tells the outcome.
pub(crate) fn write_error(text: &str) {
    let mut error = io::stderr().lock();
    let written = error
        .write_all(text.as_bytes())
        .and_then(|()| error.flush());
    drop(written);
}

#[cfg(test)]
mod tests;
