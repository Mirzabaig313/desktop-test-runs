use std::fmt;

use zeroize::Zeroizing;

/// One file the user picked: its display name, its type and its bytes. All three are wiped on drop,
/// and `Debug` prints their lengths only.
pub struct PickedFile {
    name: Zeroizing<String>,
    mime_type: Zeroizing<String>,
    bytes: Zeroizing<Vec<u8>>,
}

impl PickedFile {
    /// The caller has checked `name`, `mime_type` and the size against the limits.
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

    /// The file's display name, at most [`MAX_FILE_NAME_BYTES`](crate::MAX_FILE_NAME_BYTES). It is
    /// empty when the platform gives none.
    ///
    /// The name comes from another program and may hold `/`, `..` or control characters. Never use
    /// it as a path without checking it.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The file's type, `type/subtype` in lower case and with no `*`. It is
    /// `application/octet-stream` when the platform gives none, or none in the grammar of
    /// [`PickOptions::with_types`](crate::PickOptions::with_types).
    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }

    /// The file's bytes, at most [`MAX_PICKED_FILE_BYTES`](crate::MAX_PICKED_FILE_BYTES).
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Takes the file's bytes, which are still wiped when they drop. The name and the type are
    /// wiped now.
    pub fn into_bytes(self) -> Zeroizing<Vec<u8>> {
        self.bytes
    }
}

impl fmt::Debug for PickedFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PickedFile")
            .field("name_len", &self.name.len())
            .field("type_len", &self.mime_type.len())
            .field("bytes_len", &self.bytes.len())
            .finish()
    }
}
