//! The mapping itself: `mmap` and `munmap`, declared here for the targets
//! [`super`] names. On `target_os = "ios"` (the iPhone and Mac Catalyst) the file's size comes
//! from `lseek` and no `stat` call is made: `stat` is a "required reason" API on Apple's
//! mobile platforms.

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

// The declarations below take `size_t` as `usize` and `off_t` as `i64`. `off_t` is 64-bit on
// every target above: bionic and glibc define it as `long` on LP64, and macOS and iOS as
// `__int64_t`.
// A 32-bit build (where bionic's `off_t` is 32-bit) fails here instead of calling `mmap` with
// the wrong signature.
const _: () = assert!(
    cfg!(target_pointer_width = "64"),
    "mapped_file declares mmap for 64-bit targets only"
);

/// `PROT_READ`: 0x1 in Linux's `asm-generic/mman-common.h` (the header bionic and glibc use
/// on aarch64 and x86_64) and in Apple's `<sys/mman.h>`.
const PROT_READ: c_int = 0x1;
/// `MAP_PRIVATE`: 0x02 in Linux's `linux/mman.h` (the same on every architecture) and 0x0002
/// in Apple's `<sys/mman.h>`.
const MAP_PRIVATE: c_int = 0x2;
/// `MAP_FAILED`: `((void *) -1)` in bionic, glibc and Apple's libc alike.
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

/// `SEEK_END`: 2 in Linux's `<unistd.h>`, bionic's and Apple's `<sys/_types/_seek_set.h>`.
#[cfg(any(target_os = "ios", test))]
const SEEK_END: c_int = 2;

/// The read-only partitions whose files [`MappedFile::open`] may map: Android's. Another
/// platform's list goes to [`MappedFile::open_in`].
const SYSTEM_FOLDERS: [&str; 4] = ["/system", "/system_ext", "/product", "/vendor"];

/// A regular file mapped read-only and private. Unmapped on drop.
///
/// The one hazard of a mapping: if anything truncates the file while it is mapped,
/// reading the pages past the new end raises `SIGBUS`, and a file rewritten in place changes the
/// bytes behind a live `&[u8]`, which is undefined behaviour. [`MappedFile::open`] therefore maps
/// only on Android, and only files under the system partitions' directories, which on a stock device
/// are mounted read-only and which no app can change. [`MappedFile::open_in`] and
/// `MappedFile::open_root_owned_in` are `unsafe`: their caller answers for the files; every
/// other file is read into memory instead. The gate is a path check, deliberately not a check of the
/// mount: a rooted device, or a userdebug build whose system partition was remounted writable,
/// could still truncate a mapped font (root can already kill the app or write its memory). A
/// storage read error on such a partition raises `SIGBUS` too, where reading the file would have
/// failed with an error.
pub struct MappedFile {
    /// The start of the mapping: `len` readable bytes, mapped until `drop`.
    ptr: NonNull<u8>,
    len: usize,
}

// SAFETY: a `MappedFile` is the only owner of a read-only, private mapping of a file that nothing
// changes while it is mapped (the contract of `open_in` and `open_root_owned_in`; `open` maps from
// Android's read-only partitions alone): this process never writes those bytes and the type has no interior mutability, so reading them from several threads at once is
// sound, and `munmap` may be called from any thread, so it may be dropped on another thread
// than the one that mapped it.
unsafe impl Send for MappedFile {}
// SAFETY: as for `Send` above: `&MappedFile` only gives out shared reads of unchanging bytes.
unsafe impl Sync for MappedFile {}

impl MappedFile {
    /// `None` off Android, and when the path is not under a system partition's directory (`/system`,
    /// `/system_ext`, `/product` or `/vendor`; `/data/fonts` and `..` that leads out are
    /// not), is not a regular file, is empty, is larger than `max`, or cannot be opened or
    /// mapped. Symbolic links are followed: the file they lead to is the one checked and
    /// mapped, resolved once.
    pub fn open(path: &Path, max: u64) -> Option<MappedFile> {
        // Elsewhere a folder of one of these names is an ordinary one, which anybody may write.
        if !cfg!(target_os = "android") {
            return None;
        }
        // SAFETY: on Android the four folders are partitions mounted read-only and checked by the
        // system as it starts, so nothing changes their files while the system runs (the type's
        // doc has the rooted device).
        unsafe { MappedFile::open_in(path, max, &SYSTEM_FOLDERS) }
    }

    /// [`MappedFile::open`] with the folders the caller names: each an absolute prefix, and
    /// `path`, once its links and `..` are resolved, must lie below one of them with normal
    /// components only. `None` for an empty list. Each folder is an absolute path and not `/`.
    ///
    /// # Safety
    ///
    /// Until the [`MappedFile`] is dropped, nothing may write the file that is mapped or cut it
    /// short: no code of this process and no other process. The bytes are handed out as `&[u8]`, so
    /// a change is undefined behaviour, and a read past a new end ends the process with `SIGBUS`. A
    /// path is checked and then opened, so this must hold for every file that `path` can lead to
    /// below `folders`. Folders of a read-only system volume that neither this process nor another
    /// program can write meet it.
    pub unsafe fn open_in(path: &Path, max: u64, folders: &[&str]) -> Option<MappedFile> {
        map_file(&resolve_in(path, folders)?, max)
    }

    /// [`MappedFile::open_in`] for a file only root can change: the opened descriptor is
    /// checked before it is mapped, and `None` unless `fstat` gives root as its owner and no
    /// write bit for the group or others. The caller checked its folders, but not the folders
    /// below them or the files; this checks the very file that is mapped, so a path swapped after
    /// the folder check is judged by what it leads to, and a link put at the resolved path after
    /// that gives `None`. Not on iOS, which makes no `stat` call.
    ///
    /// # Safety
    ///
    /// As for [`MappedFile::open_in`], which is narrower here, as only root can break it: until the
    /// [`MappedFile`] is dropped, no program that runs as root, this process included, may write a
    /// root-owned file below `folders` in place or cut it short. A package manager keeps to this: it
    /// writes a new file and renames it over the old one, and the mapping keeps the old one.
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
        // SAFETY: `ptr` is the start of `len` bytes mapped readable by `map_opened` (`len` > 0,
        // so at most the file's size, which fits `isize` on 64-bit), and they stay mapped until
        // `drop`, which cannot run while this borrow of `self` lives. This process cannot write
        // them (the mapping is read-only and private), and nothing else changes the file while it is
        // mapped: `open` maps from read-only partitions alone, and the callers of `open_in` and
        // `open_root_owned_in` promise it. The tests map temporary files that nothing writes while
        // mapped.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for MappedFile {
    fn drop(&mut self) {
        // SAFETY: `ptr` and `len` are exactly the range `map_opened` mapped, unmapped here once;
        // no slice from `as_ref` outlives `self`. `munmap` asks for a page-aligned address
        // (the length need not be a multiple of the page size) and refuses a length of 0:
        // `ptr` is the address `mmap` returned, so page-aligned, and `len` is above zero. Were
        // it to fail anyway, nothing useful could be done, so the result is ignored.
        let _ = unsafe { munmap(self.ptr.as_ptr().cast::<c_void>(), self.len) };
    }
}

cfg_select! {
    target_os = "ios" => {
        /// The file at `path`, opened for reading without a `stat`: a directory opens and then
        /// fails at `mmap`, a pipe does not block the open, and `O_NOFOLLOW`
        /// refuses a link: the path is the resolved one, so a link there was put in place after
        /// the folder check.
        fn open_for_mapping(path: &Path) -> Option<File> {
            open_without_waiting(path, O_NOFOLLOW).ok()
        }

        /// The size of `file` in bytes, from `lseek`.
        fn file_len(file: &File) -> Option<u64> {
            file_len_by_seek(file)
        }
    }
    _ => {
        /// The regular file at `path`, opened for reading; links are followed.
        fn open_for_mapping(path: &Path) -> Option<File> {
            open_regular(path)
        }

        /// The size of `file` in bytes, from its metadata.
        fn file_len(file: &File) -> Option<u64> {
            file.metadata().ok().map(|meta| meta.len())
        }
    }
}

/// The size of `file` in bytes, read as the offset `lseek` gives for the end. It moves the file's
/// offset to the end, which the mapping does not use (it names offset 0 itself). `None` for an
/// error, such as a pipe.
#[cfg(any(target_os = "ios", test))]
fn file_len_by_seek(file: &File) -> Option<u64> {
    // SAFETY: `lseek` reads and writes no byte of this process: it takes a descriptor, which is
    // open for the whole call because `file` is borrowed, and moves that descriptor's offset.
    let end = unsafe { lseek(file.as_raw_fd(), 0, SEEK_END) };
    u64::try_from(end).ok()
}

/// Whether only root can change the open `file` (`fstat` on its descriptor).
#[cfg(not(target_os = "ios"))]
fn is_root_owned(file: &File) -> bool {
    use std::os::unix::fs::MetadataExt;

    file.metadata()
        .is_ok_and(|meta| only_root_writes(meta.uid(), meta.mode()))
}

/// Whether a file with this owner and mode is root's, with no write bit for the group or others.
#[cfg(not(target_os = "ios"))]
const fn only_root_writes(owner_uid: u32, mode: u32) -> bool {
    owner_uid == ROOT_UID && !others_can_write(mode)
}

/// Maps the whole of `path`, whatever its location; [`MappedFile::open_in`] checks that first.
fn map_file(path: &Path, max: u64) -> Option<MappedFile> {
    map_opened(open_for_mapping(path)?, max)
}

/// [`map_file`] for a file only root can change, at a `path` already resolved: a link there is
/// refused. The opened file is checked before anything is mapped.
#[cfg(not(target_os = "ios"))]
fn map_root_owned(path: &Path, max: u64) -> Option<MappedFile> {
    map_opened(open_regular_no_follow(path).filter(is_root_owned)?, max)
}

/// Maps the whole of `file`, when it is not empty and at most `max` bytes.
fn map_opened(file: File, max: u64) -> Option<MappedFile> {
    let size = file_len(&file)?;
    if size == 0 || size > max {
        return None;
    }
    let len = usize::try_from(size).ok()?;
    // SAFETY: with a null address hint and no `MAP_FIXED`, the kernel picks an unused range,
    // so no memory of this process is touched; `file` is open for reading for the whole call,
    // and `len` is its size, above zero. The result is checked before any use.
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
    // The mapping keeps its own reference to the file: the descriptor can be closed now.
    drop(file);
    if addr == MAP_FAILED {
        return None;
    }
    let Some(ptr) = NonNull::new(addr.cast::<u8>()) else {
        // A mapping at address 0 (only where the system allows that page) is not a valid
        // slice start: let it go.
        // SAFETY: `addr` and `len` are the mapping just made, unmapped once and never read.
        let _ = unsafe { munmap(addr, len) };
        return None;
    };
    Some(MappedFile { ptr, len })
}

/// `path` with its symbolic links and `..` resolved, when that is under one of `folders`.
/// `None` when the path cannot be resolved. [`MappedFile::open_in`] opens the path returned, so
/// the path checked is the path mapped.
fn resolve_in(path: &Path, folders: &[&str]) -> Option<PathBuf> {
    std::fs::canonicalize(path)
        .ok()
        .filter(|real| under_folders(real, folders))
}

/// [`resolve_in`] for Android's folders: `fonts.xml` names files in `/system/fonts` (some may
/// link into the others); updatable fonts in `/data/fonts`, and anything else, are not.
#[cfg(test)]
fn system_path(path: &Path) -> Option<PathBuf> {
    resolve_in(path, &SYSTEM_FOLDERS)
}

/// The check of [`MappedFile::open_in`] on a path already resolved: absolute, below one of
/// `folders` (compared component by component, so `/systemx` is not below `/system`), with at
/// least one component below it and none of them `..` or `.`. A caller that gets a path from
/// outside runs it on the path as given too, so a link that leads into a folder from elsewhere
/// is refused before any open. Each folder is an absolute path and not `/`: a folder that is
/// not is a caller's bug and fails a debug build.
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

/// [`under_folders`] for Android's folders.
#[cfg(test)]
fn under_system_dirs(path: &Path) -> bool {
    under_folders(path, &SYSTEM_FOLDERS)
}

#[cfg(test)]
mod tests;
