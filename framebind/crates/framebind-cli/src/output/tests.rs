use std::io::{self, ErrorKind, Write};

use super::write_to;
use crate::exit::Outcome;

/// A writer that keeps what it is given, or fails its writes or its flush with one error kind.
struct Writer {
    written: Vec<u8>,
    write_error: Option<ErrorKind>,
    flush_error: Option<ErrorKind>,
}

impl Writer {
    fn new(write_error: Option<ErrorKind>, flush_error: Option<ErrorKind>) -> Self {
        Self {
            written: Vec::new(),
            write_error,
            flush_error,
        }
    }
}

impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.write_error {
            Some(kind) => Err(io::Error::from(kind)),
            None => {
                self.written.extend_from_slice(bytes);
                Ok(bytes.len())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flush_error
            .map_or(Ok(()), |kind| Err(io::Error::from(kind)))
    }
}

#[test]
fn the_text_is_written_whole() {
    let mut writer = Writer::new(None, None);
    assert_eq!(write_to(&mut writer, "framebind 0.1.0\n"), Ok(()));
    assert_eq!(writer.written, b"framebind 0.1.0\n");
}

#[test]
fn a_broken_pipe_ends_quietly_with_done() {
    for mut writer in [
        Writer::new(Some(ErrorKind::BrokenPipe), None),
        Writer::new(None, Some(ErrorKind::BrokenPipe)),
    ] {
        let failure = write_to(&mut writer, "text\n").expect_err("refused");
        assert_eq!(failure.outcome(), Outcome::Done);
        assert_eq!(failure.message(), None);
    }
}

#[test]
fn another_write_error_is_a_step_failure() {
    for mut writer in [
        Writer::new(Some(ErrorKind::Other), None),
        Writer::new(Some(ErrorKind::StorageFull), None),
        Writer::new(None, Some(ErrorKind::Other)),
    ] {
        let failure = write_to(&mut writer, "text\n").expect_err("refused");
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        assert_eq!(failure.message(), Some("standard output cannot be written"));
    }
}
