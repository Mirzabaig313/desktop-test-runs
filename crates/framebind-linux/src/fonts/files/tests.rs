use std::path::{Path, PathBuf};
use std::sync::Arc;

use framebind_host::host::Log;
use framebind_host::mapped_file::{FolderProbe, FolderStatus};
use framebind_host::testing::{lines, recording_log};

use super::{FOLDERS, FontBytes, mappable_folders, open_font};

/// Folders with fixed rights, in [`FOLDERS`]' order: owner and mode (`None`: missing), and
/// whether the mount is read-only. This process can write none of them.
struct Fixed([(Option<(u32, u32)>, bool); 3]);

impl Fixed {
    fn of(&self, folder: &str) -> (Option<(u32, u32)>, bool) {
        let at = FOLDERS.iter().position(|f| *f == folder).expect("listed");
        self.0[at]
    }
}

impl FolderProbe for Fixed {
    fn status(&self, folder: &str) -> Option<FolderStatus> {
        let (owner_uid, mode) = self.of(folder).0?;
        Some(FolderStatus { owner_uid, mode })
    }

    fn is_writable(&self, _folder: &str) -> bool {
        false
    }

    fn is_on_read_only_mount(&self, folder: &str) -> bool {
        self.of(folder).1
    }
}

/// The folders kept of [`FOLDERS`], and the lines logged.
fn kept(probe: &Fixed) -> (Vec<&'static str>, Vec<String>) {
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let kept = mappable_folders(&FOLDERS, probe, &log);
    (kept, lines(&recorded))
}

#[test]
fn a_debian_machine_drops_its_local_folder() {
    // `/usr/local/share/fonts` is `root:staff 2775` on Debian, and there is no Flatpak.
    let probe = Fixed([
        (Some((0, 0o040_755)), false),
        (Some((0, 0o042_775)), false),
        (None, false),
    ]);
    let (folders, log) = kept(&probe);
    assert_eq!(folders, ["/usr/share/fonts"]);
    assert_eq!(log, ["font_dir_skipped=1"], "a missing folder is no skip");
}

#[test]
fn a_flatpak_sandbox_keeps_its_folders() {
    let nobody = Some((65534, 0o040_755));
    let (folders, log) = kept(&Fixed([(nobody, true), (None, true), (nobody, true)]));
    assert_eq!(folders, ["/usr/share/fonts", "/run/host/fonts"]);
    assert!(log.is_empty(), "{log:?}");
}

/// A root-owned 644 file every Unix has, with its links resolved, and its folder.
fn root_file() -> (PathBuf, String) {
    let path = std::fs::canonicalize("/etc/passwd").expect("a Unix has one");
    let folder = path.parent().and_then(Path::to_str).expect("its folder");
    let folder = folder.to_owned();
    (path, folder)
}

#[test]
fn a_file_outside_kept_folders_is_read() {
    let (path, folder) = root_file();
    let file = path.to_str().expect("utf-8");
    let inside = open_font(file, &[&folder]);
    assert!(matches!(inside, Some(FontBytes::Mapped(_))), "inside");
    for (case, folders) in [("other folder", vec!["/nowhere"]), ("none kept", vec![])] {
        let outside = open_font(file, &folders);
        assert!(matches!(outside, Some(FontBytes::Read(_))), "{case}");
    }
}

#[test]
fn a_file_others_can_write_is_read() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("framebind-linux-fonts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp folder");
    let path = dir.join("font.ttf");
    std::fs::write(&path, b"font").expect("temp file");
    // Refused by its mode when the tests run as root too.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).expect("chmod");
    let folder = std::fs::canonicalize(&dir).expect("canonical");
    let opened = open_font(
        path.to_str().expect("utf-8"),
        &[folder.to_str().expect("utf-8")],
    );
    std::fs::remove_dir_all(&dir).expect("removed");
    assert!(matches!(opened, Some(FontBytes::Read(bytes)) if bytes == b"font"));
}

#[test]
fn a_missing_file_gives_no_bytes() {
    assert!(open_font("/nowhere/font.ttf", &FOLDERS).is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn the_system_probe_reads_a_folders_rights() {
    use super::SystemFolders;

    let root = SystemFolders.status("/usr").expect("every Linux has it");
    assert_eq!(root.mode & 0o170_000, 0o040_000, "a folder");
    assert_eq!(SystemFolders.status("/nowhere"), None);
    let temp = std::env::temp_dir();
    let temp = temp.to_str().expect("utf-8");
    assert!(SystemFolders.is_writable(temp));
    assert!(!SystemFolders.is_on_read_only_mount(temp));
    assert!(!SystemFolders.is_writable("/nowhere"));
    assert!(!SystemFolders.is_on_read_only_mount("/nowhere"));
}
