//! The picked file's handle.
//!
//! It is opened here and not by `std`, which would copy the path to buffers that it frees unwiped.

use std::fs::File;
use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};

use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_TYPE_DISK, GetFileType, OPEN_EXISTING,
};
use windows::core::PCWSTR;

use crate::shell_source::OpenedFile;
use crate::wide_path::WidePath;

/// Opens the file at `path` to read it, sharing it as `std` does, so one that another program has
/// open can be picked. What it is and its size are asked of the handle, so they are of the file
/// that is read, whatever the path leads to by then.
pub(super) fn open(path: &WidePath) -> io::Result<OpenedFile> {
    // SAFETY: the path ends in a NUL (`WidePath`) and lives past the call. No security
    // attributes: no child process gets the handle. No template.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(path.with_nul().as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            // Without `FILE_FLAG_BACKUP_SEMANTICS` a folder does not open.
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .map_err(|error| io::Error::from_raw_os_error(error.code().0))?;
    // SAFETY: the handle is open, and nothing closes it before `file` drops.
    let is_on_disk = unsafe { GetFileType(handle) } == FILE_TYPE_DISK;
    // SAFETY: the handle is open and nothing else closes it.
    let file = File::from(unsafe { OwnedHandle::from_raw_handle(handle.0) });
    // It asks the handle (`GetFileInformationByHandle`), and fails for a disk opened as a device.
    let metadata = file.metadata()?;
    Ok(OpenedFile {
        is_regular: is_on_disk && metadata.is_file(),
        size: metadata.len(),
        bytes: Box::new(file),
    })
}
