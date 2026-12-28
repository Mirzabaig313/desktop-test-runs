//! The entry for the `portal_answer` fuzz target in `fuzz/`, and what the entries of the plugin halves
//! make their input into a message with. The module exists only when cargo-fuzz builds with
//! `--cfg fuzzing`, so the stable build never sees it.

use zbus::message::Message;

pub use crate::notification::fuzz_entry::portal_answer;

/// The codes of the header fields.
pub const PATH: u8 = 1;
/// The field of the interface.
pub const INTERFACE: u8 = 2;
/// The field of the method or the signal.
pub const MEMBER: u8 = 3;
/// The field of the error's name.
pub const ERROR_NAME: u8 = 4;
/// The field of the program that sent the message.
pub const SENDER: u8 = 7;
const REPLY_TO: u8 = 5;
const SIGNATURE: u8 = 8;

/// The number of the call that every answer and every error is for.
pub const REPLY_SERIAL: u32 = 7;

/// The type of a call.
pub const METHOD_CALL: u8 = 1;
/// The answer to a call.
pub const METHOD_RETURN: u8 = 2;
/// The error in an answer's place.
pub const ERROR: u8 = 3;
/// A signal.
pub const SIGNAL: u8 = 4;

/// An input as a message's body: the first byte chooses one of `signatures` and, in its highest bit,
/// the byte order; the rest is the body.
#[derive(Clone, Copy, Debug)]
pub struct Input<'a> {
    /// The place of its signature in the list.
    pub shape: usize,
    /// The body.
    pub body: &'a [u8],
    signature: &'a str,
    is_big_endian: bool,
}

impl<'a> Input<'a> {
    /// `None` for an empty input.
    pub fn new(bytes: &'a [u8], signatures: &[&'a str]) -> Option<Input<'a>> {
        let (first, body) = bytes.split_first()?;
        let shape = usize::from(first & 0x7f) % signatures.len();
        Some(Input {
            shape,
            body,
            signature: signatures[shape],
            is_big_endian: first & 0x80 != 0,
        })
    }

    /// The four bytes of the body at `at` as a number.
    pub fn number_at(&self, at: usize) -> Option<u32> {
        let bytes = self.body.get(at..at + 4)?.try_into().ok()?;
        Some(if self.is_big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }

    /// The message of the type `kind` with the text header `fields` and this body, read the way the
    /// connection reads what comes over its socket, header and all. `None` when `zbus` refuses it.
    pub fn message(&self, kind: u8, fields: &[(u8, &str)]) -> Option<Message> {
        const VERSION: u8 = 1;
        let order = if self.is_big_endian { b'B' } else { b'l' };
        let mut message = vec![order, kind, 0, VERSION];
        // Any serial but 0.
        for number in [self.body.len(), 77, 0] {
            message.extend(self.number(number));
        }
        let start = message.len();
        for (code, text) in fields {
            let kind = if *code == PATH { b'o' } else { b's' };
            begin_field(&mut message, *code, kind);
            message.extend(self.number(text.len()));
            message.extend(text.as_bytes());
            message.push(0);
        }
        if matches!(kind, METHOD_RETURN | ERROR) {
            begin_field(&mut message, REPLY_TO, b'u');
            message.extend(self.number(REPLY_SERIAL as usize));
        }
        if !self.signature.is_empty() {
            begin_field(&mut message, SIGNATURE, b'g');
            message.push(u8::try_from(self.signature.len()).ok()?);
            message.extend(self.signature.as_bytes());
            message.push(0);
        }
        let fields_len = self.number(message.len() - start);
        message[start - 4..start].copy_from_slice(&fields_len);
        message.resize(message.len().next_multiple_of(8), 0);
        message.extend(self.body);
        Message::from_parts(message, &mut Vec::new()).ok()
    }

    /// A number as the message has it. No input is near 4 GiB.
    fn number(&self, number: usize) -> [u8; 4] {
        let number = number as u32;
        if self.is_big_endian {
            number.to_be_bytes()
        } else {
            number.to_le_bytes()
        }
    }
}

/// A field starts at a multiple of 8, with its code and the type of its value.
fn begin_field(message: &mut Vec<u8>, code: u8, kind: u8) {
    message.resize(message.len().next_multiple_of(8), 0);
    message.extend([code, 1, kind, 0]);
}
