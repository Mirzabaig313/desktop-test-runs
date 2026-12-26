use std::path::PathBuf;

use super::{LinuxSystem, MAX_FILE_BYTES, read_assignment};
use crate::source::System;

/// A folder in the temporary one, deleted when this drops.
struct TestFolder(PathBuf);

impl TestFolder {
    fn new(name: &str) -> TestFolder {
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("framebind-demo-{pid}-{name}"));
        std::fs::create_dir(&path).expect("a new folder");
        TestFolder(path)
    }

    fn file(&self, name: &str, bytes: &[u8]) {
        std::fs::write(self.0.join(name), bytes).expect("a file");
    }

    /// A system with its files in this folder.
    fn system(&self) -> LinuxSystem {
        LinuxSystem {
            model_file: self.0.join("model"),
            os_release_files: vec![self.0.join("first"), self.0.join("second")],
        }
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_version_reads_as_in_a_shell() {
    for (text, version) in [
        ("NAME=Fedora\nVERSION_ID=41\nID=fedora\n", Some("41")),
        ("VERSION_ID=\"24.04\"", Some("24.04")),
        ("VERSION_ID='13'\n", Some("13")),
        (
            "VERSION_ID=\"a\\\"b\\\\c\\$d\\`e\\f\"",
            Some("a\"b\\c$d`e\\f"),
        ),
        ("VERSION_ID='a\\b'", Some("a\\b")),
        ("VERSION_ID=\"\"", Some("")),
        ("VERSION_ID=", Some("")),
        ("VERSION_ID=1\nVERSION_ID=2\n", Some("2")),
        ("VERSION_ID=12\r\n", Some("12")),
        // None, and none that is this one.
        ("", None),
        ("NAME=Arch Linux\n", None),
        (
            "#VERSION_ID=1\nMY_VERSION_ID=2\nVERSION_ID_X=3\nVERSION_ID\n",
            None,
        ),
        // Quotes that do not match.
        ("VERSION_ID=\"41", None),
        ("VERSION_ID='41", None),
        ("VERSION_ID='", None),
        ("VERSION_ID='4'1'", None),
        ("VERSION_ID='41'1", None),
        ("VERSION_ID=\"", None),
        ("VERSION_ID=\"4\"1", None),
        ("VERSION_ID=\"41\\\"", None),
    ] {
        let read = read_assignment(text, "VERSION_ID");
        assert_eq!(read.as_deref(), version, "{text:?}");
    }
}

#[test]
fn the_first_description_alone_counts() {
    let folder = TestFolder::new("first");
    assert_eq!(folder.system().os_version(), None);
    folder.file("second", b"VERSION_ID=2\n");
    assert_eq!(folder.system().os_version().as_deref(), Some("2"));
    folder.file("first", b"VERSION_ID=1\n");
    assert_eq!(folder.system().os_version().as_deref(), Some("1"));
    folder.file("first", b"NAME=Rolling\n");
    assert_eq!(folder.system().os_version(), None, "not taken from both");
}

#[test]
fn a_line_past_the_bound_is_not_read() {
    let folder = TestFolder::new("bound");
    let bound = usize::try_from(MAX_FILE_BYTES).expect("64 KiB");
    let kept = b"\nVERSION_ID=1\n";
    let mut text = vec![b'#'; bound - kept.len() - "VERSION_ID=2".len()];
    text.extend_from_slice(kept);
    // The bound cuts this line to `VERSION_ID=2`.
    text.extend_from_slice(b"VERSION_ID=22\nVERSION_ID=3\n");
    folder.file("first", &text);
    let version = folder.system().os_version();
    // Not `assert_eq!`: a wrong one is 64 KiB.
    assert!(version.as_deref() == Some("1"));
}

#[test]
fn the_model_is_its_files_line() {
    let folder = TestFolder::new("model");
    assert_eq!(folder.system().model(), None, "most boards have no file");
    for (bytes, model) in [
        (&b"ThinkPad X1 \n"[..], "ThinkPad X1"),
        (b"XPS 13", "XPS 13"),
        (b"\n", ""),
        (b"a\xffb\n", "a\u{fffd}b"),
    ] {
        folder.file("model", bytes);
        assert_eq!(folder.system().model().as_deref(), Some(model));
    }
}

#[test]
fn a_folder_is_no_file() {
    let folder = TestFolder::new("folder");
    std::fs::create_dir(folder.0.join("model")).expect("a folder");
    assert_eq!(folder.system().model(), None);
}

#[cfg(target_os = "linux")]
#[test]
fn this_machine_tells_its_version() {
    let system = LinuxSystem::new();
    // Each distribution has the file; a rolling one gives no version in it.
    let has_file = std::path::Path::new("/etc/os-release").exists();
    let text = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let has_version = has_file && text.lines().any(|line| line.starts_with("VERSION_ID="));
    assert_eq!(system.os_version().is_some(), has_version);
    let has_model = std::path::Path::new("/sys/class/dmi/id/product_name").exists();
    assert_eq!(system.model().is_some(), has_model);
}
