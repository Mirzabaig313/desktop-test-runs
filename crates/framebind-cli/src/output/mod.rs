//! Writes the tool's own text. `print!` and `eprintln!` panic when the reader has closed the pipe,
//! which would exit with 101.

use std::io::{self, ErrorKind, Write};

use crate::exit::Failure;

/// Writes to standard output. A closed pipe ends the run with exit 0, any other error with exit 1.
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

/// A failed write is ignored: there is no other place to report it.
pub(crate) fn write_error(text: &str) {
    let mut error = io::stderr().lock();
    let written = error
        .write_all(text.as_bytes())
        .and_then(|()| error.flush());
    drop(written);
}

/// Where a build writes. Standard output takes the progress and the result, standard error the
/// command lines and warnings.
pub(crate) trait Console {
    fn out(&self, text: &str) -> Result<(), Failure>;
    fn err(&self, text: &str);
}

pub(crate) struct Terminal;

impl Console for Terminal {
    fn out(&self, text: &str) -> Result<(), Failure> {
        write_out(text)
    }

    fn err(&self, text: &str) {
        write_error(text);
    }
}

#[cfg(test)]
mod tests;
