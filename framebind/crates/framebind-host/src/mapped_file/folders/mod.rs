//! The start-up check of the font folders a desktop host maps from: a folder the process could
//! change, or one that anyone but root could, is dropped, and files under it are read, not
//! mapped.
//!
//! [`MappedFile::open_in`](super::MappedFile::open_in) checks a path and then opens it, so a
//! folder someone else can write leaves a window between the two, and its documentation makes
//! naming only folders the process cannot write the caller's duty. Android's partitions and
//! Apple's sealed system volume keep that duty by construction; a Linux distribution's
//! `/usr/local/share/fonts` may be writable by a local admin group. The host checks each listed
//! folder once, at start, through a [`FolderProbe`]: on Linux `access(folder, W_OK)` and the
//! owner and mode bits of `stat`. The check narrows the window; it does not close it for a
//! folder whose rights change later.

/// A folder's owner and mode bits, as `stat` gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FolderStatus {
    /// The owner's user id: 0 is root.
    pub owner_uid: u32,
    /// `st_mode`: the file type and the permission bits.
    pub mode: u32,
}

/// What the check asks of the file system, so tests fake it.
pub trait FolderProbe {
    /// The folder's [`FolderStatus`], or `None` when it cannot be read (it does not exist, or
    /// is not reachable).
    fn status(&self, folder: &str) -> Option<FolderStatus>;
    /// Whether this process can write the folder (`access(folder, W_OK)`).
    fn is_writable(&self, folder: &str) -> bool;
}

/// The owner a kept folder must have: root.
const ROOT_UID: u32 = 0;

/// The group-write and other-write bits of a mode (`S_IWGRP | S_IWOTH`).
const GROUP_OR_OTHER_WRITE: u32 = 0o022;

/// `folders` without each one the process can write, one not owned by root, one its group or
/// others can write, and one `probe` cannot read, in their order. The host maps fonts only
/// under the folders kept, and logs how many it dropped.
pub fn drop_writable_folders<'a>(folders: &[&'a str], probe: &impl FolderProbe) -> Vec<&'a str> {
    folders
        .iter()
        .copied()
        .filter(|folder| is_root_read_only(folder, probe))
        .collect()
}

/// Whether only root can change `folder`, and this process cannot.
fn is_root_read_only(folder: &str, probe: &impl FolderProbe) -> bool {
    let Some(status) = probe.status(folder) else {
        return false;
    };
    status.owner_uid == ROOT_UID
        && status.mode & GROUP_OR_OTHER_WRITE == 0
        && !probe.is_writable(folder)
}

#[cfg(test)]
mod tests;
