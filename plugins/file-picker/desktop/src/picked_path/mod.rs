//! The path of the picked file, from the URI the portal gives. The URI comes from another process,
//! so anything but the plain path of a local file is refused.

use std::fmt;

use zeroize::Zeroizing;

/// With no host. The path's slash follows.
const FILE_SCHEME: &str = "file://";

/// The scheme and a path of 4,096 bytes, Linux's longest (`PATH_MAX`), each percent-encoded in
/// three.
pub(crate) const MAX_URI_BYTES: usize = FILE_SCHEME.len() + 3 * 4_096;

const REPLACEMENT: char = char::REPLACEMENT_CHARACTER;

/// The absolute path of a picked file, as raw bytes. It is wiped when it drops. `Debug` shows its
/// length only.
pub(crate) struct PickedPath(Zeroizing<Vec<u8>>);

impl PickedPath {
    /// `None` for a URI of another scheme or with a host, a path that is not absolute, goes up
    /// (`..`) or ends in no name, a NUL, an encoded slash, a broken percent-encoding, a query, a
    /// fragment, or a URI over [`MAX_URI_BYTES`].
    ///
    /// Bytes that should have been encoded, such as a space, are taken as they are.
    pub(crate) fn from_uri(uri: &str) -> Option<PickedPath> {
        if uri.len() > MAX_URI_BYTES {
            return None;
        }
        let encoded = uri.strip_prefix(FILE_SCHEME)?;
        if !encoded.starts_with('/') || encoded.contains(['?', '#']) {
            return None;
        }
        let path = PickedPath(decode_percent(encoded.as_bytes())?);
        let goes_up = path.0.split(|byte| *byte == b'/').any(|part| part == b"..");
        let has_name = !matches!(path.file_name(), b"" | b".");
        (!goes_up && has_name && !path.0.contains(&0)).then_some(path)
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub(crate) fn file_name(&self) -> &[u8] {
        self.0
            .rsplit_once(|byte| *byte == b'/')
            .map_or(&self.0[..], |(_, name)| name)
    }

    /// The file's name as text, with U+FFFD for each sequence that is not UTF-8.
    pub(crate) fn display_name(&self) -> Zeroizing<String> {
        let name = self.file_name();
        let len: usize = name
            .utf8_chunks()
            .map(|chunk| {
                chunk.valid().len() + replacement(chunk.invalid()).map_or(0, char::len_utf8)
            })
            .sum();
        // Allocated at its full size: a string that grows frees its old block unwiped.
        let mut shown = Zeroizing::new(String::with_capacity(len));
        for chunk in name.utf8_chunks() {
            shown.push_str(chunk.valid());
            shown.extend(replacement(chunk.invalid()));
        }
        shown
    }
}

fn replacement(invalid: &[u8]) -> Option<char> {
    (!invalid.is_empty()).then_some(REPLACEMENT)
}

/// Decodes each `%` with two hexadecimal digits. `None` for a `%` without them, and for an encoded
/// slash, which no file name holds.
fn decode_percent(encoded: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    // Never grows: a decoded byte takes one encoded byte or three.
    let mut decoded = Zeroizing::new(Vec::with_capacity(encoded.len()));
    let mut rest = encoded.iter();
    while let Some(byte) = rest.next() {
        let byte = if *byte == b'%' {
            let byte = 16 * hex_digit(*rest.next()?)? + hex_digit(*rest.next()?)?;
            if byte == b'/' {
                return None;
            }
            byte
        } else {
            *byte
        };
        decoded.push(byte);
    }
    Some(decoded)
}

fn hex_digit(byte: u8) -> Option<u8> {
    let digit = char::from(byte).to_digit(16)?;
    u8::try_from(digit).ok()
}

impl fmt::Debug for PickedPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PickedPath")
            .field("len", &self.0.len())
            .finish()
    }
}

#[cfg(test)]
mod tests;
