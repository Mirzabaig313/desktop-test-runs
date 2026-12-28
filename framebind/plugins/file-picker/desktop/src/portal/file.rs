//! Reads the picked file and the system's list of types. Either path may lead to anything.

use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use framebind_core::plugin::PluginError;
use framebind_plugin_file_picker::platform::{ErrorCode, ItemReader, PickReply, PickedItem};

use crate::mime::type_by_name;
use crate::picked_path::PickedPath;

/// From `asm-generic/fcntl.h`, which x86-64 and arm64 use. Opening a pipe then does not wait for
/// its writer.
const O_NONBLOCK: i32 = 0o4000;
/// From the same header. Opening a terminal then does not make it the app's.
const O_NOCTTY: i32 = 0o400;

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
compile_error!("check this system's O_NONBLOCK and O_NOCTTY in its asm/fcntl.h first");

/// The rest of the list is not read. A type only it names is `application/octet-stream`.
pub(super) const MAX_GLOBS_BYTES: u64 = 1024 * 1024;

/// `globs` is the path of the system's list of types.
pub(super) struct PortalItem {
    pub(super) path: PickedPath,
    pub(super) globs: PathBuf,
}

impl PickedItem for PortalItem {
    fn read(self: Box<Self>, reader: &ItemReader<'_>) -> Result<PickReply, PluginError> {
        let path = Path::new(OsStr::from_bytes(self.path.as_bytes()));
        let (mut file, size) = open_regular(path).map_err(|_| ErrorCode::Unreadable)?;
        let globs = read_globs(&self.globs);
        let mime_type = type_by_name(self.path.file_name(), &globs);
        reader.read(&self.path.display_name(), mime_type, Some(size), &mut file)
    }
}

/// Opens the regular file at `path` and returns its size. Anything else is an error, at once.
///
/// The check is made on the open file, so it holds for what is read, whatever the path leads to by
/// then.
fn open_regular(path: &Path) -> io::Result<(File, u64)> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOCTTY)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok((file, metadata.len()))
}

/// The whole lines within the first [`MAX_GLOBS_BYTES`] of the list. Empty when it cannot be read.
fn read_globs(path: &Path) -> Vec<u8> {
    let mut globs = Vec::new();
    let read =
        open_regular(path).and_then(|(file, _)| file.take(MAX_GLOBS_BYTES).read_to_end(&mut globs));
    match read {
        Err(_) => globs.clear(),
        // The last line may be cut, and a cut pattern is another one.
        Ok(read) if read as u64 == MAX_GLOBS_BYTES => {
            let whole = globs.iter().rposition(|byte| *byte == b'\n').unwrap_or(0);
            globs.truncate(whole);
        }
        Ok(_) => {}
    }
    globs
}
