//! Decides at the start which font folders a desktop host may map from. Files in other folders are
//! read into memory.
//!
//! [`MappedFile::open_in`](super::MappedFile::open_in) checks a path and then opens it, so it is
//! only safe for folders that nobody but root can write. `/usr/local/share/fonts` can be writable
//! by an admin group. The check runs once, so rights that change later are not noticed.
//!
//! A read-only mount waives the owner, since root's folders show as uid 65534 in a Flatpak sandbox.
//! A user's own folder on such a mount passes too, so after [`drop_writable_folders`] map files
//! with `MappedFile::open_root_owned_in`, which checks each file's owner, never with a plain
//! `open_in`.

/// A folder's owner and mode, from `stat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FolderStatus {
    /// The owner's user id. 0 is root.
    pub owner_uid: u32,
    /// `st_mode`: the file type and the permission bits.
    pub mode: u32,
}

/// What the check asks of the file system. Tests fake it.
pub trait FolderProbe {
    /// The folder's owner and mode. `None` if it cannot be read.
    fn status(&self, folder: &str) -> Option<FolderStatus>;
    /// Whether this process can write the folder (`access` with `W_OK`).
    fn is_writable(&self, folder: &str) -> bool;
    /// Whether the folder is on a read-only mount (`ST_RDONLY` of `statvfs`). `false` if unknown.
    fn is_on_read_only_mount(&self, folder: &str) -> bool;
}

pub(super) const ROOT_UID: u32 = 0;

/// `S_IWGRP | S_IWOTH`.
const GROUP_OR_OTHER_WRITE: u32 = 0o022;

pub(super) const fn others_can_write(mode: u32) -> bool {
    mode & GROUP_OR_OTHER_WRITE != 0
}

/// The folders that a host may map fonts from, in their order. Dropped are those that this process,
/// their group or others can write, those not owned by root unless on a read-only mount, and those
/// that `probe` cannot read.
pub fn drop_writable_folders<'a>(folders: &[&'a str], probe: &impl FolderProbe) -> Vec<&'a str> {
    folders
        .iter()
        .copied()
        .filter(|folder| is_kept(folder, probe))
        .collect()
}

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
