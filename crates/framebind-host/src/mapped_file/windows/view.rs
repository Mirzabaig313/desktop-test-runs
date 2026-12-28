//! The mapping through a section object, and the file's security descriptor.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};

use super::security::{Refusal, only_administrators_change};

/// `winnt.h`.
const PAGE_READONLY: u32 = 0x02;
/// `memoryapi.h`.
const FILE_MAP_READ: u32 = 0x04;
/// `OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION` (`winnt.h`).
const OWNER_AND_ACCESS_LIST: u32 = 0x1 | 0x4;
/// While the file is open, nobody can open it for writing or delete it.
const FILE_SHARE_READ: u32 = 0x1;
/// Opens a link itself, which is then no regular file.
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
/// Needed to open a folder.
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

/// The longest security descriptor read, in bytes. A font of Windows has about 300. A file with a
/// longer one is read, not mapped.
const MAX_DESCRIPTOR_BYTES: usize = 4096;
const DESCRIPTOR_WORDS: usize = MAX_DESCRIPTOR_BYTES / size_of::<u32>();

// Signatures from `memoryapi.h` and `securitybaseapi.h`.
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    /// Null on failure.
    fn CreateFileMappingW(
        file: RawHandle,
        attributes: *const c_void,
        protection: u32,
        max_size_high: u32,
        max_size_low: u32,
        name: *const u16,
    ) -> RawHandle;
    /// Null on failure.
    fn MapViewOfFile(
        mapping: RawHandle,
        access: u32,
        offset_high: u32,
        offset_low: u32,
        len: usize,
    ) -> *mut c_void;
    fn UnmapViewOfFile(address: *const c_void) -> i32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    /// Writes a self-relative descriptor of at most `len` bytes, and its length to `needed`.
    fn GetKernelObjectSecurity(
        object: RawHandle,
        what: u32,
        descriptor: *mut c_void,
        len: u32,
        needed: *mut u32,
    ) -> i32;
}

/// A regular file mapped read-only. Unmapped on drop.
///
/// Windows does not let a mapped file be truncated, but its bytes can still change, and a storage
/// error during a page fault ends the process. So a file is mapped only from a folder that the host
/// names, and only if nobody but the system and its administrators can change it.
pub struct MappedFile {
    /// The start of `len` readable bytes.
    ptr: NonNull<u8>,
    len: usize,
}

// SAFETY: the view is read-only, and only administrators can change the file (`map_checked`), so
// threads may read it at once. A view belongs to the process, so any thread may unmap it.
unsafe impl Send for MappedFile {}
// SAFETY: as for `Send`. `&MappedFile` gives out shared reads only.
unsafe impl Sync for MappedFile {}

impl MappedFile {
    /// Maps the file at `path` if it lies below one of `folders` with links resolved, is a regular
    /// file of 1 to `max` bytes, and only the system and its administrators can change it. The
    /// rights are those of the open file, so a path swapped after the check is judged by what is
    /// there.
    pub fn open_administrator_owned_in(
        path: &Path,
        max: u64,
        folders: &[impl AsRef<Path>],
    ) -> Option<MappedFile> {
        map_checked(&resolve_in(path, folders)?, max)
    }
}

impl AsRef<[u8]> for MappedFile {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: `ptr` is the start of a view of `len` bytes that stays mapped until `drop`. This
        // process never writes the file, and `map_checked` ensures that only administrators can.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for MappedFile {
    fn drop(&mut self) {
        // SAFETY: the address from `MapViewOfFile`, unmapped once, with no borrow left. An error
        // cannot be handled, so it is ignored.
        let _ = unsafe { UnmapViewOfFile(self.ptr.as_ptr().cast()) };
    }
}

/// Whether only the system and its administrators can change the content of `folder`. `false` if it
/// cannot be opened.
pub fn only_administrators_change_folder(folder: &Path) -> bool {
    open_folder(folder).is_ok_and(|folder| rights_of(&folder).is_ok())
}

/// Opens a folder to read its rights. Links are followed.
pub(super) fn open_folder(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

/// Checks that only administrators can change the open `file`.
///
/// # Errors
///
/// Why others can, or [`Refusal::Malformed`] if the descriptor cannot be read or is longer than
/// [`MAX_DESCRIPTOR_BYTES`].
pub(super) fn rights_of(file: &File) -> Result<(), Refusal> {
    // Words, since Windows wants the descriptor aligned.
    let mut words = [0u32; DESCRIPTOR_WORDS];
    let mut needed = 0;
    // SAFETY: `file` is open with `READ_CONTROL`, a part of every open for reading. The length
    // passed is that of `words`, and `words` and `needed` outlive the call.
    let read = unsafe {
        GetKernelObjectSecurity(
            file.as_raw_handle(),
            OWNER_AND_ACCESS_LIST,
            words.as_mut_ptr().cast(),
            MAX_DESCRIPTOR_BYTES as u32,
            &mut needed,
        )
    };
    let len = usize::try_from(needed).map_err(|_| Refusal::Malformed)?;
    if read == 0 || len > MAX_DESCRIPTOR_BYTES {
        return Err(Refusal::Malformed);
    }
    let mut bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
    bytes.truncate(len);
    only_administrators_change(&bytes)
}

/// Maps the file at `path`, which is resolved, if [`rights_of`] allows it. A link there is newer
/// than the check, and is refused.
pub(super) fn map_checked(path: &Path, max: u64) -> Option<MappedFile> {
    let file = open_without_following(path).ok()?;
    // Read from the handle, so they are those of the mapped file.
    if !file.metadata().ok()?.is_file() || rights_of(&file).is_err() {
        return None;
    }
    map_opened(&file, max)
}

fn open_without_following(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Maps all of `file`, unless it is empty or larger than `max` bytes. The view keeps its own
/// reference to the file.
fn map_opened(file: &File, max: u64) -> Option<MappedFile> {
    let size = file.metadata().ok()?.len();
    if size == 0 || size > max {
        return None;
    }
    let len = usize::try_from(size).ok()?;
    // SAFETY: `file` is open for reading. Null attributes and no name are allowed, and a size of 0
    // means the file's own.
    let mapping = unsafe {
        CreateFileMappingW(
            file.as_raw_handle(),
            ptr::null(),
            PAGE_READONLY,
            0,
            0,
            ptr::null(),
        )
    };
    if mapping.is_null() {
        return None;
    }
    // SAFETY: the handle just made, which nothing else owns and `CloseHandle` closes.
    let mapping = unsafe { OwnedHandle::from_raw_handle(mapping) };
    // SAFETY: `mapping` is open and readable. `len` is the size of the section, and the share mode
    // keeps the file from changing size.
    let view = unsafe { MapViewOfFile(mapping.as_raw_handle(), FILE_MAP_READ, 0, 0, len) };
    // A view holds its section, so the handle can be closed.
    let ptr = NonNull::new(view.cast::<u8>())?;
    Some(MappedFile { ptr, len })
}

/// `path` with its links resolved, if that is below one of `folders`. The folders are resolved too,
/// which also gives both the case that the disk has.
fn resolve_in(path: &Path, folders: &[impl AsRef<Path>]) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).ok()?;
    let below = |folder: &Path| {
        std::fs::canonicalize(folder)
            .is_ok_and(|folder| real != folder && real.starts_with(&folder))
    };
    folders
        .iter()
        .any(|folder| below(folder.as_ref()))
        .then_some(real)
}
