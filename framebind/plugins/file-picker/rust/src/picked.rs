//! A picked file: what a reply that decodes carries, wiped when it drops.

use std::fmt;

use zeroize::Zeroizing;

/// One file the user picked: its display name, its type and its bytes.
///
/// The name, the type and the bytes are wiped on drop. The bytes are the reply's own buffer,
/// moved to its front in place: no other copy of them is made on the way. Its `Debug` prints the
/// three lengths only.
pub struct PickedFile {
    name: Zeroizing<String>,
    mime_type: Zeroizing<String>,
    bytes: Zeroizing<Vec<u8>>,
}

impl PickedFile {
    /// A file of a reply that passed every check: `name` is at most `MAX_FILE_NAME_BYTES`,
    /// `mime_type` a file type of at most `MAX_TYPE_BYTES`, `bytes` within the cap.
    pub(crate) fn new(
        name: Zeroizing<String>,
        mime_type: Zeroizing<String>,
        bytes: Zeroizing<Vec<u8>>,
    ) -> PickedFile {
        PickedFile {
            name,
            mime_type,
            bytes,
        }
    }

    /// The file's display name as the platform gives it, at most `MAX_FILE_NAME_BYTES`; empty
    /// when the platform gives none.
    ///
    /// It is the provider's text: it may hold `/`, `..` or control characters. Never use it as
    /// a path without checking it.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The file's type, `type/subtype` in lower case (the grammar of
    /// `PickOptions::with_types`, with no `*`); the platform half lower-cases the platform's
    /// type in ASCII and sends `application/octet-stream` when there is none or it is outside the
    /// grammar.
    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }

    /// The file's bytes, at most `MAX_PICKED_FILE_BYTES`.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The file's bytes.
    ///
    /// They leave the file here and are still wiped when they drop; the name and the type are
    /// wiped now.
    pub fn into_bytes(self) -> Zeroizing<Vec<u8>> {
        self.bytes
    }
}

/// The lengths of the name, the type and the bytes; never their contents.
impl fmt::Debug for PickedFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PickedFile")
            .field("name_len", &self.name.len())
            .field("type_len", &self.mime_type.len())
            .field("bytes_len", &self.bytes.len())
            .finish()
    }
}
