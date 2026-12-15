//! The mapping itself: a view of the file through a section object, and the read of the file's
//! security descriptor.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};

use super::security::{Refusal, only_administrators_change};

/// `PAGE_READONLY` (`winnt.h`).
const PAGE_READONLY: u32 = 0x02;
/// `FILE_MAP_READ` (`memoryapi.h`), which is `SECTION_MAP_READ`.
const FILE_MAP_READ: u32 = 0x04;
/// `OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION` (`winnt.h`).
const OWNER_AND_ACCESS_LIST: u32 = 0x1 | 0x4;
/// `FILE_SHARE_READ`: while the file is open here, nobody opens it for writing or deletes it, and
/// the open fails when somebody has it open for writing.
const FILE_SHARE_READ: u32 = 0x1;
/// `FILE_FLAG_OPEN_REPARSE_POINT`: a link is opened itself, and is then no regular file.
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
/// `FILE_FLAG_BACKUP_SEMANTICS`, without which a folder does not open.
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

/// The longest security descriptor read, in bytes; a font of Windows has about 300. A longer one
/// counts as one that others can write, so its file is read.
const MAX_DESCRIPTOR_BYTES: usize = 4096;
const DESCRIPTOR_WORDS: usize = MAX_DESCRIPTOR_BYTES / size_of::<u32>();

// The signatures are those of `memoryapi.h` and `securitybaseapi.h`: `BOOL` is an `i32`, `DWORD`
// a `u32`, `SIZE_T` a `usize` and `HANDLE` a pointer.
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    /// `HANDLE CreateFileMappingW(HANDLE, LPSECURITY_ATTRIBUTES, DWORD, DWORD, DWORD, LPCWSTR)`:
    /// null when it fails.
    fn CreateFileMappingW(
        file: RawHandle,
        attributes: *const c_void,
        protection: u32,
        max_size_high: u32,
        max_size_low: u32,
        name: *const u16,
    ) -> RawHandle;
    /// `LPVOID MapViewOfFile(HANDLE, DWORD, DWORD, DWORD, SIZE_T)`: null when it fails.
    fn MapViewOfFile(
        mapping: RawHandle,
        access: u32,
        offset_high: u32,
        offset_low: u32,
        len: usize,
    ) -> *mut c_void;
    /// `BOOL UnmapViewOfFile(LPCVOID)`.
    fn UnmapViewOfFile(address: *const c_void) -> i32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    /// `BOOL GetKernelObjectSecurity(HANDLE, SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, DWORD,
    /// LPDWORD)`: writes a self-relative descriptor of at most `len` bytes and its length.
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
/// The hazards differ from `mmap`'s. A mapped file cannot be cut short on Windows, but its bytes
/// can still change under the mapping, and a storage error while a page is read ends the process
/// where a read would have failed with an error. So a file is mapped only from a folder the host
/// names, and only when the system and its administrators alone can change it, who could change
/// this process too; every other file is read into memory instead.
pub struct MappedFile {
    /// The start of the view: `len` readable bytes, mapped until `drop`.
    ptr: NonNull<u8>,
    len: usize,
}

// SAFETY: a `MappedFile` is the only owner of a read-only view of a file that this process never
// writes and that only administrators can (`map_checked`), and the type has no interior
// mutability, so reading the view from several threads at once is sound. A view belongs to the
// process and not to a thread, so it may be unmapped on another thread than the one that mapped
// it.
unsafe impl Send for MappedFile {}
// SAFETY: as for `Send` above: `&MappedFile` only gives out shared reads of unchanging bytes.
unsafe impl Sync for MappedFile {}

impl MappedFile {
    /// The file at `path` mapped, the twin of the other platforms' `open_root_owned_in`. `None`
    /// unless it lies below one of `folders` once the links and the `..` of both are resolved, is
    /// a regular file of 1 to `max` bytes, and can be changed by nobody but the system and its
    /// administrators: the owner and the access list of the open file decide that, so a path
    /// swapped after it was resolved is judged by what is there, and a link put there is refused.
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
        // SAFETY: `ptr` is the start of a view of `len` bytes, above zero and at most the file's
        // size, that `map_opened` mapped readable. It stays mapped until `drop`, which cannot run
        // while this borrow of `self` lives. This process has no writable view of the file, and
        // `map_checked` lets only files through that nobody but the administrators can change.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for MappedFile {
    fn drop(&mut self) {
        // SAFETY: `ptr` is the address `MapViewOfFile` gave, unmapped here once; no slice from
        // `as_ref` outlives `self`. Were it to fail, nothing could be done, so the result is
        // ignored.
        let _ = unsafe { UnmapViewOfFile(self.ptr.as_ptr().cast()) };
    }
}

/// Whether nobody but the system and its administrators can change what `folder` holds: the
/// host asks it of the fonts folder once, at its start. `false` for one that cannot be opened.
pub fn only_administrators_change_folder(folder: &Path) -> bool {
    open_folder(folder).is_ok_and(|folder| rights_of(&folder).is_ok())
}

/// The folder at `path`, opened to be asked about; links are followed.
pub(super) fn open_folder(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

/// Whether only administrators can change the open `file`.
///
/// # Errors
/// Why others can, or [`Refusal::Malformed`] when its descriptor cannot be read or is longer than
/// [`MAX_DESCRIPTOR_BYTES`].
pub(super) fn rights_of(file: &File) -> Result<(), Refusal> {
    // Words, not bytes: Windows asks for a descriptor aligned as its numbers are.
    let mut words = [0u32; DESCRIPTOR_WORDS];
    let mut needed = 0;
    // SAFETY: `file` is open for the whole call, with the right to read its descriptor
    // (`READ_CONTROL`, a part of every open for reading). The descriptor goes to `words`, whose
    // length in bytes is passed, and its length to `needed`; both outlive the call.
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

/// The file at a `path` already resolved, mapped when [`rights_of`] lets it. A link there was put
/// in place after that, and is refused.
pub(super) fn map_checked(path: &Path, max: u64) -> Option<MappedFile> {
    let file = open_without_following(path).ok()?;
    // Asked of the handle: the kind and the rights are those of the very file that is mapped.
    if !file.metadata().ok()?.is_file() || rights_of(&file).is_err() {
        return None;
    }
    map_opened(&file, max)
}

/// The file at `path` opened for reading, a link opened as itself.
fn open_without_following(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Maps the whole of `file`, when it is not empty and at most `max` bytes. The view keeps its own
/// reference to the file, so `file` can be closed after.
fn map_opened(file: &File, max: u64) -> Option<MappedFile> {
    let size = file.metadata().ok()?.len();
    if size == 0 || size > max {
        return None;
    }
    let len = usize::try_from(size).ok()?;
    // SAFETY: `file` is open for reading for the whole call. Null attributes and no name are
    // allowed, and a size of 0 takes the file's own. No memory of this process is touched.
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
    // SAFETY: `mapping` is the open handle just made, owned by nothing else, and closed by
    // `CloseHandle`, as `OwnedHandle` does.
    let mapping = unsafe { OwnedHandle::from_raw_handle(mapping) };
    // SAFETY: `mapping` is open for the whole call and allows reading. `len` is the file's size,
    // which the section was made with: the file cannot have shrunk since, as the handle's share
    // mode lets nobody write it. The system picks the address; the result is checked below.
    let view = unsafe { MapViewOfFile(mapping.as_raw_handle(), FILE_MAP_READ, 0, 0, len) };
    // A view holds its section, so the handle can go now.
    let ptr = NonNull::new(view.cast::<u8>())?;
    Some(MappedFile { ptr, len })
}

/// `path` with its links and `..` resolved, when that is below one of `folders`, each resolved
/// the same way. Resolving gives both the case the disk has, so they compare as they are
/// written: Windows' own paths to its fonts are in capitals.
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
