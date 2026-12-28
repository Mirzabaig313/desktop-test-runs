//! The mapping with `mmap`. On `target_os = "ios"` the file's size comes from `lseek`, since `stat`
//! is a required-reason API there.

use std::ffi::{c_int, c_void};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Component, Path, PathBuf};
use std::ptr::{self, NonNull};

#[cfg(not(target_os = "ios"))]
use super::folders::{ROOT_UID, others_can_write};
#[cfg(target_os = "ios")]
use super::regular_file::{O_NOFOLLOW, open_without_waiting};
#[cfg(not(target_os = "ios"))]
use super::regular_file::{open_regular, open_regular_no_follow};

// The declarations below use `i64` for `off_t`, which is wrong on a 32-bit target.
const _: () = assert!(
    cfg!(target_pointer_width = "64"),
    "mapped_file declares mmap for 64-bit targets only"
);

/// Linux's `asm-generic/mman-common.h` and Apple's `<sys/mman.h>`.
const PROT_READ: c_int = 0x1;
/// Linux's `linux/mman.h` and Apple's `<sys/mman.h>`.
const MAP_PRIVATE: c_int = 0x2;
/// `(void *) -1` in every libc here.
const MAP_FAILED: *mut c_void = ptr::without_provenance_mut(usize::MAX);

unsafe extern "C" {
    /// `void *mmap(void *addr, size_t len, int prot, int flags, int fd, off_t offset)`.
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: i64,
    ) -> *mut c_void;
    /// `int munmap(void *addr, size_t len)`.
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
    /// `off_t lseek(int fd, off_t offset, int whence)`.
    #[cfg(any(target_os = "ios", test))]
    fn lseek(fd: c_int, offset: i64, whence: c_int) -> i64;
}

/// The same in Linux's and Apple's headers.
#[cfg(any(target_os = "ios", test))]
const SEEK_END: c_int = 2;

/// Android's read-only partitions, from which [`MappedFile::open`] maps.
const SYSTEM_FOLDERS: [&str; 4] = ["/system", "/system_ext", "/product", "/vendor"];

/// A regular file mapped read-only and private. Unmapped on drop.
///
/// If the file is truncated while it is mapped, a read past its new end raises `SIGBUS`, and a file
/// rewritten in place changes the bytes behind a live `&[u8]`, which is undefined behaviour. So
/// [`MappedFile::open`] maps only from Android's read-only system partitions, and the other
/// constructors are `unsafe`. A read error of the storage raises `SIGBUS` too.
///
/// Only the path is checked, not the mount: on a rooted device a system partition can be writable.
pub struct MappedFile {
    /// The start of `len` readable bytes.
    ptr: NonNull<u8>,
    len: usize,
}

// SAFETY: the mapping is read-only and nothing changes the file (the contract of the constructors),
// so threads may read it at once. `munmap` may be called on any thread.
unsafe impl Send for MappedFile {}
// SAFETY: as for `Send`. `&MappedFile` gives out shared reads only.
unsafe impl Sync for MappedFile {}

impl MappedFile {
    /// Maps a file below `/system`, `/system_ext`, `/product` or `/vendor` on Android, following
    /// links. `None` on any other system, and for a file that is elsewhere, not regular, empty or
    /// larger than `max`.
    pub fn open(path: &Path, max: u64) -> Option<MappedFile> {
        // Elsewhere a folder of such a name could be writable.
        if !cfg!(target_os = "android") {
            return None;
        }
        // SAFETY: these partitions are mounted read-only and verified by the system, so their files
        // do not change.
        unsafe { MappedFile::open_in(path, max, &SYSTEM_FOLDERS) }
    }

    /// [`MappedFile::open`] with other folders. `path`, with its links resolved, must lie below one
    /// of them. Each folder is an absolute path other than `/`.
    ///
    /// # Safety
    ///
    /// Until the [`MappedFile`] is dropped, no process may write or truncate the file. This must
    /// hold for every file below `folders` that `path` can lead to, since the path is checked
    /// before it is opened. A read-only system volume meets it.
    pub unsafe fn open_in(path: &Path, max: u64, folders: &[&str]) -> Option<MappedFile> {
        map_file(&resolve_in(path, folders)?, max)
    }

    /// [`MappedFile::open_in`] for a file that only root can change. `None` unless the open file is
    /// owned by root and not writable by its group or others. A path swapped after the folder check
    /// is judged by what it leads to, and a link put there is refused.
    ///
    /// # Safety
    ///
    /// Until the [`MappedFile`] is dropped, no program that runs as root may write or truncate a
    /// root-owned file below `folders` in place. Package managers meet this: they rename a new file
    /// over the old one, and the mapping keeps the old one.
    #[cfg(not(target_os = "ios"))]
    pub unsafe fn open_root_owned_in(
        path: &Path,
        max: u64,
        folders: &[&str],
    ) -> Option<MappedFile> {
        map_root_owned(&resolve_in(path, folders)?, max)
    }
}

impl AsRef<[u8]> for MappedFile {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: `ptr` is the start of `len` bytes that stay mapped until `drop`. The mapping is
        // read-only, and nothing else changes the file (the contract of the constructors).
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for MappedFile {
    fn drop(&mut self) {
        // SAFETY: exactly the range that `map_opened` mapped, unmapped once, with no borrow left.
        // An error cannot be handled, so it is ignored.
        let _ = unsafe { munmap(self.ptr.as_ptr().cast::<c_void>(), self.len) };
    }
}

cfg_select! {
    target_os = "ios" => {
        /// Opens the file without a `stat`. A folder opens and then fails at `mmap`. The path is
        /// resolved, so a link there is newer than the check, and `O_NOFOLLOW` refuses it.
        fn open_for_mapping(path: &Path) -> Option<File> {
            open_without_waiting(path, O_NOFOLLOW).ok()
        }

        fn file_len(file: &File) -> Option<u64> {
            file_len_by_seek(file)
        }
    }
    _ => {
        fn open_for_mapping(path: &Path) -> Option<File> {
            open_regular(path)
        }

        fn file_len(file: &File) -> Option<u64> {
            file.metadata().ok().map(|meta| meta.len())
        }
    }
}

/// The file's size from `lseek`, which moves the offset. The mapping does not use the offset.
/// `None` for a pipe.
#[cfg(any(target_os = "ios", test))]
fn file_len_by_seek(file: &File) -> Option<u64> {
    // SAFETY: `lseek` accesses no memory of this process, and `file` keeps the descriptor open.
    let end = unsafe { lseek(file.as_raw_fd(), 0, SEEK_END) };
    u64::try_from(end).ok()
}

#[cfg(not(target_os = "ios"))]
fn is_root_owned(file: &File) -> bool {
    use std::os::unix::fs::MetadataExt;

    file.metadata()
        .is_ok_and(|meta| only_root_writes(meta.uid(), meta.mode()))
}

/// Owned by root, and not writable by the group or others.
#[cfg(not(target_os = "ios"))]
const fn only_root_writes(owner_uid: u32, mode: u32) -> bool {
    owner_uid == ROOT_UID && !others_can_write(mode)
}

/// Maps all of `path`, wherever it is.
fn map_file(path: &Path, max: u64) -> Option<MappedFile> {
    map_opened(open_for_mapping(path)?, max)
}

/// Maps `path`, which is resolved, if only root can change the opened file. A link there is
/// refused.
#[cfg(not(target_os = "ios"))]
fn map_root_owned(path: &Path, max: u64) -> Option<MappedFile> {
    map_opened(open_regular_no_follow(path).filter(is_root_owned)?, max)
}

/// Maps all of `file`, unless it is empty or larger than `max` bytes.
fn map_opened(file: File, max: u64) -> Option<MappedFile> {
    let size = file_len(&file)?;
    if size == 0 || size > max {
        return None;
    }
    let len = usize::try_from(size).ok()?;
    // SAFETY: with a null hint and no `MAP_FIXED` the kernel picks an unused range. `file` stays
    // open during the call, and `len` is not zero.
    let addr = unsafe {
        mmap(
            ptr::null_mut(),
            len,
            PROT_READ,
            MAP_PRIVATE,
            file.as_raw_fd(),
            0,
        )
    };
    // The mapping keeps its own reference to the file.
    drop(file);
    if addr == MAP_FAILED {
        return None;
    }
    let Some(ptr) = NonNull::new(addr.cast::<u8>()) else {
        // Address 0 cannot be the start of a slice.
        // SAFETY: the mapping just made, unmapped once and never read.
        let _ = unsafe { munmap(addr, len) };
        return None;
    };
    Some(MappedFile { ptr, len })
}

/// `path` with its links resolved, if that is below one of `folders`. The result is what gets
/// opened, so the checked path is the mapped one.
fn resolve_in(path: &Path, folders: &[&str]) -> Option<PathBuf> {
    std::fs::canonicalize(path)
        .ok()
        .filter(|real| under_folders(real, folders))
}

#[cfg(test)]
fn system_path(path: &Path) -> Option<PathBuf> {
    resolve_in(path, &SYSTEM_FOLDERS)
}

/// Whether `path`, already resolved, lies below one of `folders`. Compared by component, so
/// `/systemx` is not below `/system`, and a `.` or `..` is refused. Check a path from outside also
/// as given, so that a link from elsewhere is refused before any open.
///
/// Each folder must be an absolute path other than `/`, which debug builds assert.
pub fn under_folders(path: &Path, folders: &[&str]) -> bool {
    debug_assert!(
        folders.iter().all(|f| f.starts_with('/') && *f != "/"),
        "a folder is an absolute path and not the root"
    );
    folders.iter().any(|folder| {
        path.strip_prefix(folder).is_ok_and(|below| {
            below.components().next().is_some()
                && below
                    .components()
                    .all(|c| matches!(c, Component::Normal(_)))
        })
    })
}

#[cfg(test)]
fn under_system_dirs(path: &Path) -> bool {
    under_folders(path, &SYSTEM_FOLDERS)
}

#[cfg(test)]
mod tests;
