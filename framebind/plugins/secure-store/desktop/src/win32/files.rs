//! The file that a put writes, by its handle.
//!
//! **Why not `std`:** `fs::rename` and `fs::remove_file` open a file by its name and act on it in a
//! second step. Between the two the name can come to mean another file, or the file another name. A
//! clean-up that opened a temporary file so could delete it after another process had renamed it to
//! a secret. Here the file is open, and shared with nobody, from the moment it is made until it has
//! its last name, so nothing else opens it at all.
//!
//! What Microsoft's pages say of the parts:
//!
//! - `CreateFileW`: a write-through request "also causes NTFS to flush any metadata changes, such
//!   as a time stamp update or a rename operation, that result from processing the request"; "Not
//!   all hard disk hardware supports this write-through capability". Another file system says
//!   nothing.
//! - `FILE_RENAME_INFORMATION`: with POSIX semantics a file is replaced "even if there are existing
//!   handles to it", and these stay valid. Without them it is not replaced while it is open.
//! - `FILE_DISPOSITION_INFORMATION_EX`: with POSIX semantics a name is gone once the handle that
//!   deleted it is closed.
//!
//! The headers give both classes from Windows 10, version 1607. A file system that has no POSIX
//! semantics refuses the class, and the older one is asked then.

use std::fs::{File, OpenOptions};
use std::io;
use std::mem::{offset_of, size_of};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{self, Path};

use windows::Win32::Foundation::{GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX, FILE_DISPOSITION_INFO_EX_FLAGS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_WRITE_THROUGH, FILE_INFO_BY_HANDLE_CLASS,
    FILE_RENAME_INFO, FileDispositionInfo, FileDispositionInfoEx, FileRenameInfo, FileRenameInfoEx,
    SetFileInformationByHandle,
};

use super::code_of;
use crate::blob_files::names::verbatim;

/// `FILE_RENAME_FLAG_REPLACE_IF_EXISTS` and `FILE_RENAME_FLAG_POSIX_SEMANTICS` of `winbase.h`,
/// which the bindings do not have.
const RENAME_REPLACE: u32 = 1;
const RENAME_POSIX: u32 = 2;

/// Windows' codes for a class that this file system does not have: `ERROR_INVALID_FUNCTION`,
/// `ERROR_NOT_SUPPORTED` and `ERROR_INVALID_PARAMETER`, as `std` takes them.
const NOT_KNOWN: [i32; 3] = [1, 50, 87];

/// Makes the file `path`, which must not exist, and shares it with nobody.
pub(crate) fn create(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .access_mode(GENERIC_WRITE.0 | DELETE.0)
        .share_mode(0)
        .custom_flags(FILE_FLAG_WRITE_THROUGH.0)
        .open(path)
}

/// Opens the file `path` to delete it, and shares it with nobody: refused while anyone has it open.
pub(crate) fn open_to_delete(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(DELETE.0)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
}

/// Gives the open `file` the name `to`, in the place of the file that has it.
///
/// This is `std`'s second way for `ERROR_ACCESS_DENIED`, taken first and through a handle that was
/// open before. Its first way, `MoveFileExW`, is not needed: it opens by name.
pub(crate) fn rename(file: &File, to: &Path) -> io::Result<()> {
    let to = verbatim(&path::absolute(to)?);
    match set_name(file, FileRenameInfoEx, RENAME_REPLACE | RENAME_POSIX, &to) {
        // The older class reads one byte there, which is not 0 for "replace".
        Err(error) if is_not_known(&error) => set_name(file, FileRenameInfo, RENAME_REPLACE, &to),
        done => done,
    }
}

fn set_name(
    file: &File,
    class: FILE_INFO_BY_HANDLE_CLASS,
    flags: u32,
    to: &[u16],
) -> io::Result<()> {
    let too_long = |_| io::Error::from(io::ErrorKind::InvalidFilename);
    let name_bytes = u32::try_from(size_of_val(to)).map_err(too_long)?;
    // The struct ends with the first unit of the name; the others and an ending zero lie behind it.
    let size = offset_of!(FILE_RENAME_INFO, FileName) + size_of_val(to) + size_of::<u16>();
    let size = size.max(size_of::<FILE_RENAME_INFO>());
    let whole_size = u32::try_from(size).map_err(too_long)?;
    let mut block = vec![0_u64; size.div_ceil(size_of::<u64>())];
    let info = block.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    const { assert!(align_of::<FILE_RENAME_INFO>() <= align_of::<u64>()) };
    // SAFETY: `block` is initialised, lives past this block, is aligned for the struct (checked
    // above) and holds `size` bytes: the struct, and from `FileName` on the whole of `to` with one
    // more unit. So each write is inside it. Its zeros are a null `RootDirectory` and the end of
    // the name. `to` is another block.
    unsafe {
        (&raw mut (*info).Anonymous.Flags).write(flags);
        (&raw mut (*info).FileNameLength).write(name_bytes);
        let name = (&raw mut (*info).FileName).cast::<u16>();
        to.as_ptr().copy_to_nonoverlapping(name, to.len());
    }
    // SAFETY: `file` is an open handle for the call, made with `DELETE`, which a rename needs.
    // `info` points to `whole_size` initialised bytes of the struct that belongs to both classes.
    let set = unsafe {
        SetFileInformationByHandle(handle(file), class, info.cast_const().cast(), whole_size)
    };
    set.map_err(|error| io_error(&error))
}

/// Deletes the open `file`: its name is gone once the handle is closed.
pub(crate) fn delete(file: &File) -> io::Result<()> {
    let flags = FILE_DISPOSITION_FLAG_DELETE.0 | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0;
    let posix = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_INFO_EX_FLAGS(flags),
    };
    match set(file, FileDispositionInfoEx, &posix) {
        Err(error) if is_not_known(&error) => {
            let older = FILE_DISPOSITION_INFO { DeleteFile: true };
            set(file, FileDispositionInfo, &older)
        }
        done => done,
    }
}

/// Sets what `class` stands for to `info`, the struct that belongs to it.
fn set<T>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS, info: &T) -> io::Result<()> {
    let size = u32::try_from(size_of::<T>()).map_err(io::Error::other)?;
    // SAFETY: `file` is an open handle for the call, and `info` a live value of `size` bytes, so
    // the call reads no other bytes, whatever the class.
    let set =
        unsafe { SetFileInformationByHandle(handle(file), class, (&raw const *info).cast(), size) };
    set.map_err(|error| io_error(&error))
}

fn handle(file: &File) -> HANDLE {
    HANDLE(file.as_raw_handle())
}

fn is_not_known(error: &io::Error) -> bool {
    error
        .raw_os_error()
        .is_some_and(|code| NOT_KNOWN.contains(&code))
}

fn io_error(error: &windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(code_of(error).cast_signed())
}
