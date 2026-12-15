use super::{FolderProbe, FolderStatus, drop_writable_folders};

/// A file system of folders with fixed rights: each folder's status (`None`: it cannot be
/// read) and whether this process can write it.
struct FakeFolders<'a>(&'a [(&'static str, Option<FolderStatus>, bool)]);

impl FolderProbe for FakeFolders<'_> {
    fn status(&self, folder: &str) -> Option<FolderStatus> {
        self.0.iter().find(|(f, ..)| *f == folder)?.1
    }

    fn is_writable(&self, folder: &str) -> bool {
        self.0
            .iter()
            .any(|(f, _, writable)| *f == folder && *writable)
    }

    fn is_on_read_only_mount(&self, _folder: &str) -> bool {
        false
    }
}

/// [`FakeFolders`] on read-only mounts.
struct ReadOnlyMounts<'a>(FakeFolders<'a>);

impl FolderProbe for ReadOnlyMounts<'_> {
    fn status(&self, folder: &str) -> Option<FolderStatus> {
        self.0.status(folder)
    }

    fn is_writable(&self, folder: &str) -> bool {
        self.0.is_writable(folder)
    }

    fn is_on_read_only_mount(&self, _folder: &str) -> bool {
        true
    }
}

/// `drwxr-xr-x root root`, as `/usr/share/fonts` is on a distribution.
const ROOT_READ_ONLY: Option<FolderStatus> = Some(FolderStatus {
    owner_uid: 0,
    mode: 0o040_755,
});

const SYSTEM: &str = "/usr/share/fonts";
const LOCAL: &str = "/usr/local/share/fonts";

#[test]
fn a_root_owned_read_only_folder_stays() {
    let probe = FakeFolders(&[
        (SYSTEM, ROOT_READ_ONLY, false),
        (LOCAL, ROOT_READ_ONLY, false),
    ]);
    assert_eq!(
        drop_writable_folders(&[SYSTEM, LOCAL], &probe),
        [SYSTEM, LOCAL]
    );
}

#[test]
fn a_writable_folder_is_dropped() {
    // Root-owned and mode 755, yet this process can write it (it runs as root, or an ACL
    // grants it).
    let probe = FakeFolders(&[
        (SYSTEM, ROOT_READ_ONLY, false),
        (LOCAL, ROOT_READ_ONLY, true),
    ]);
    assert_eq!(drop_writable_folders(&[SYSTEM, LOCAL], &probe), [SYSTEM]);
}

#[test]
fn a_folder_not_owned_by_root_is_dropped() {
    let user = Some(FolderStatus {
        owner_uid: 1000,
        mode: 0o040_755,
    });
    let probe = FakeFolders(&[(SYSTEM, ROOT_READ_ONLY, false), (LOCAL, user, false)]);
    assert_eq!(drop_writable_folders(&[SYSTEM, LOCAL], &probe), [SYSTEM]);
}

#[test]
fn a_group_writable_folder_is_dropped() {
    // `drwxrwsr-x root staff`: a local admin group can write it.
    let group = Some(FolderStatus {
        owner_uid: 0,
        mode: 0o042_775,
    });
    let probe = FakeFolders(&[(SYSTEM, ROOT_READ_ONLY, false), (LOCAL, group, false)]);
    assert_eq!(drop_writable_folders(&[SYSTEM, LOCAL], &probe), [SYSTEM]);
}

#[test]
fn a_world_writable_folder_is_dropped() {
    // Sticky as `/tmp` is: the bit does not make a folder anyone may write safe to map.
    let world = Some(FolderStatus {
        owner_uid: 0,
        mode: 0o041_777,
    });
    let probe = FakeFolders(&[(SYSTEM, ROOT_READ_ONLY, false), (LOCAL, world, false)]);
    assert_eq!(drop_writable_folders(&[SYSTEM, LOCAL], &probe), [SYSTEM]);
}

#[test]
fn a_folder_the_probe_cannot_read_is_dropped() {
    let probe = FakeFolders(&[(SYSTEM, ROOT_READ_ONLY, false), (LOCAL, None, false)]);
    assert_eq!(drop_writable_folders(&[SYSTEM, LOCAL], &probe), [SYSTEM]);
    let empty = FakeFolders(&[]);
    assert!(
        drop_writable_folders(&[SYSTEM], &empty).is_empty(),
        "a folder the probe does not know is dropped too"
    );
}

#[test]
fn the_kept_folders_keep_their_order() {
    let probe = FakeFolders(&[
        (SYSTEM, ROOT_READ_ONLY, false),
        (LOCAL, ROOT_READ_ONLY, false),
    ]);
    assert_eq!(
        drop_writable_folders(&[LOCAL, SYSTEM], &probe),
        [LOCAL, SYSTEM]
    );
}

/// The host's fonts in a Flatpak sandbox.
const FLATPAK_HOST: &str = "/run/host/fonts";

/// `drwxr-xr-x nobody nogroup`: root's folder seen from inside a Flatpak user namespace.
const OVERFLOW_OWNER: Option<FolderStatus> = Some(FolderStatus {
    owner_uid: 65534,
    mode: 0o040_755,
});

#[test]
fn a_read_only_mount_keeps_any_owner() {
    let user = Some(FolderStatus {
        owner_uid: 1000,
        mode: 0o040_755,
    });
    let folders = [
        (FLATPAK_HOST, OVERFLOW_OWNER, false),
        (SYSTEM, ROOT_READ_ONLY, false),
        (LOCAL, user, false),
    ];
    let names = [FLATPAK_HOST, SYSTEM, LOCAL];
    assert_eq!(
        drop_writable_folders(&names, &ReadOnlyMounts(FakeFolders(&folders))),
        names
    );
    assert_eq!(
        drop_writable_folders(&names, &FakeFolders(&folders)),
        [SYSTEM],
        "on a writable mount the owner counts"
    );
}

#[test]
fn a_read_only_mount_waives_only_the_owner() {
    let group = Some(FolderStatus {
        owner_uid: 0,
        mode: 0o042_775,
    });
    let probe = ReadOnlyMounts(FakeFolders(&[
        (FLATPAK_HOST, OVERFLOW_OWNER, true),
        (SYSTEM, None, false),
        (LOCAL, group, false),
    ]));
    assert!(
        drop_writable_folders(&[FLATPAK_HOST, SYSTEM, LOCAL], &probe).is_empty(),
        "writable here, unreadable, and group-writable"
    );
}
