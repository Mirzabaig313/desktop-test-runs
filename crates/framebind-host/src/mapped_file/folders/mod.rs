//! The start-up check of the font folders a desktop host maps from: a folder the process could
//! change, or one that anyone but root could, is dropped, and files under it are read, not
//! mapped.
//!
//! [`MappedFile::open_in`](super::MappedFile::open_in) checks a path and then opens it, so a
//! folder someone else can write leaves a window between the two, and its documentation makes
//! naming only folders the process cannot write the caller's duty. Android's partitions and
//! Apple's sealed system volume keep that duty by construction; a Linux distribution's
//! `/usr/local/share/fonts` may be writable by a local admin group. The host checks each listed
//! folder once, at start, through a [`FolderProbe`]: on Linux `access(folder, W_OK)`, the owner
//! and mode bits of `stat`, and `ST_RDONLY` of `statvfs`. The check narrows the window; it does
//! not close it for a folder whose rights change later.
//!
//! The owner does not count on a read-only mount: in a Flatpak sandbox's user namespace, root's
//! folders show as owned by uid 65534. The write bits still count there, since the same folder
//! can be writable through another mount of its file system. The rule waives the owner, whoever
//! that is, so a user's own folder on a read-only mount passes. It is therefore safe only with
//! the check of each file ([`MappedFile::open_root_owned_in`](super::MappedFile)), which asks for
//! root as the owner of the very file that is mapped; a plain
//! [`MappedFile::open_in`](super::MappedFile::open_in) must not follow
//! [`drop_writable_folders`].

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
    /// Whether the folder is on a file system mounted read-only (`statvfs`'s `ST_RDONLY`);
    /// `false` when that cannot be read.
    fn is_on_read_only_mount(&self, folder: &str) -> bool;
}

/// The owner a kept folder must have off a read-only mount, and a mapped file everywhere: root.
pub(super) const ROOT_UID: u32 = 0;

/// The group-write and other-write bits of a mode (`S_IWGRP | S_IWOTH`).
const GROUP_OR_OTHER_WRITE: u32 = 0o022;

/// Whether `mode` lets the group or others write.
pub(super) const fn others_can_write(mode: u32) -> bool {
    mode & GROUP_OR_OTHER_WRITE != 0
}

/// `folders` without each one the process can write, one its group or others can write, one
/// not owned by root (unless it is on a read-only mount), and one `probe` cannot read, in their
/// order. The host maps fonts only under the folders kept, and logs how many it dropped.
pub fn drop_writable_folders<'a>(folders: &[&'a str], probe: &impl FolderProbe) -> Vec<&'a str> {
    folders
        .iter()
        .copied()
        .filter(|folder| is_kept(folder, probe))
        .collect()
}

/// Whether only root can change `folder`, or no one can through its mount, and this process
/// cannot.
fn is_kept(folder: &str, probe: &impl FolderProbe) -> bool {
    let Some(status) = probe.status(folder) else {
        return false;
    };
    (status.owner_uid == ROOT_UID || probe.is_on_read_only_mount(folder))
        && !others_can_write(status.mode)
        && !probe.is_writable(folder)
}

#[cfg(test)]
mod tests;
