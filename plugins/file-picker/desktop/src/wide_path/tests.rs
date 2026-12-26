use framebind_test::free_spy::watch;

use super::*;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn path(text: &str) -> WidePath {
    WidePath::from_shell(&units(text)).unwrap_or_else(|| panic!("a file's path: {text}"))
}

/// The whole path, checked to end in its one NUL.
fn opened_by(path: &WidePath) -> String {
    let (nul, rest) = path.0.split_last().expect("a NUL");
    assert_eq!(*nul, 0);
    assert!(!rest.contains(&0));
    String::from_utf16(rest).expect("a path of text")
}

#[test]
fn a_file_is_opened_by_its_exact_path() {
    for (given, opened) in [
        (r"C:\a.txt", r"\\?\C:\a.txt"),
        (
            r"z:\Some Folder\Ünï 📄.pdf",
            r"\\?\z:\Some Folder\Ünï 📄.pdf",
        ),
        (r"\\?\C:\a.txt", r"\\?\C:\a.txt"),
        (r"\\server\share\a.txt", r"\\?\UNC\server\share\a.txt"),
        (r"\\?\UNC\server\share\b\a", r"\\?\UNC\server\share\b\a"),
        (r"\\?\unc\server\share\a", r"\\?\UNC\server\share\a"),
        (r"\\host@SSL\DavWWWRoot\a", r"\\?\UNC\host@SSL\DavWWWRoot\a"),
        // With the prefix these are files' names, not devices.
        (r"C:\folder\NUL", r"\\?\C:\folder\NUL"),
        (r"C:\folder\COM1.txt", r"\\?\C:\folder\COM1.txt"),
        // Without it Windows would open the file `a`.
        (r"C:\folder\a. ", r"\\?\C:\folder\a. "),
        (r"C:\pipe\a", r"\\?\C:\pipe\a"),
        (r"\\server\pipes\a", r"\\?\UNC\server\pipes\a"),
    ] {
        assert_eq!(opened_by(&path(given)), opened, "{given}");
    }
}

#[test]
fn what_names_no_file_is_refused() {
    for given in [
        "",
        "a.txt",
        r"folder\a.txt",
        r"\a.txt",
        "C:",
        "C:a.txt",
        r"C:\",
        r"C:\folder\",
        r"CD:\a.txt",
        r"1:\a.txt",
        r"é:\a.txt",
        "C:/a.txt",
        r"C:\folder/a.txt",
        r"C:\folder\\a.txt",
        r"C:\folder\..\a.txt",
        r"C:\.\a.txt",
        r"C:\a.txt:stream",
        "C:\\a.txt\0",
        "C:\\a\0b.txt",
        r"\\",
        r"\\server",
        r"\\server\share",
        r"\\server\share\",
        r"\\server\\a.txt",
        r"\\server\..\share\a.txt",
        // Devices, pipes and volumes by number.
        r"\\.\C:\a.txt",
        r"\\.\pipe\name",
        r"\\.\PhysicalDrive0",
        r"\\?\pipe\name",
        r"\\?\GLOBALROOT\Device\Null",
        r"\\?\Volume{26a21bda-a627-11d7-9931-806e6f6e6963}\a.txt",
        r"\\?\\C:\a.txt",
        r"\\?\UNC\?\C:\a.txt",
        r"\\?\UNC\.\pipe\name",
        r"\\server\pipe\name",
        r"\\server\PIPE\name",
        r"\\server\mailslot\name",
        r"\\server\IPC$\name",
        r"\\?\UNC\server\pipe\name",
        r"\??\C:\a.txt",
        "file:///C:/a.txt",
        "https://example.com/a.txt",
        "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
    ] {
        assert!(WidePath::from_shell(&units(given)).is_none(), "{given:?}");
    }
}

#[test]
fn a_path_has_a_longest_length() {
    // The prefix, the NUL and the path are the whole.
    let longest = MAX_PATH_UNITS - VERBATIM.len() - 1;
    let mut given = units(r"C:\");
    given.resize(longest, u16::from(b'a'));
    let path = WidePath::from_shell(&given).expect("the longest path");
    assert_eq!(path.0.len(), MAX_PATH_UNITS);
    given.push(u16::from(b'a'));
    assert!(WidePath::from_shell(&given).is_none());
}

#[test]
fn an_unpaired_surrogate_is_shown_replaced_and_opened_as_it_is() {
    for (name, shown) in [
        (vec![0x61, 0xd800, 0x62], "a\u{fffd}b"),
        (vec![0xdc00], "\u{fffd}"),
        (vec![0xd800, 0xd800], "\u{fffd}\u{fffd}"),
        (vec![0xd83d, 0xdcc4], "📄"),
    ] {
        let mut given = units(r"C:\folder\");
        given.extend_from_slice(&name);
        let path = WidePath::from_shell(&given).expect("a file's path");
        assert_eq!(path.display_name().as_str(), shown);
        let mut opened = units(r"\\?\C:\folder\");
        opened.extend_from_slice(&name);
        opened.push(0);
        assert_eq!(*path.0, opened);
    }
}

#[test]
fn a_shown_name_is_the_last_part() {
    assert_eq!(path(r"C:\a.b\c d.TXT").display_name().as_str(), "c d.TXT");
    assert_eq!(path(r"\\server\share\é").display_name().as_str(), "é");
}

#[test]
fn neither_the_path_nor_the_name_reallocates() {
    let path = path(r"C:\folder\é📄.txt");
    assert_eq!(path.0.capacity(), path.0.len());
    let name = path.display_name();
    assert_eq!(name.capacity(), name.len());
}

#[test]
fn an_extension_starts_at_the_last_dot_of_the_name() {
    for (given, extension) in [
        (r"C:\a.tar.gz", Some(".gz")),
        (r"C:\a.TXT", Some(".TXT")),
        (r"C:\.gitignore", Some(".gitignore")),
        (r"C:\a.", None),
        (r"C:\folder.d\a", None),
    ] {
        let path = path(given);
        assert_eq!(path.extension(), extension.map(units).as_deref(), "{given}");
    }
}

#[test]
fn debug_hides_the_path() {
    let shown = format!("{:?}", path(r"C:\secret.txt"));
    assert_eq!(shown, "WidePath { len: 18 }");
}

#[test]
fn the_path_and_its_name_are_wiped() {
    // The marker as the units of a path, and as the text of a name.
    for marker in ["m\0a\0r\0k\0e\0r\0", "marker"] {
        let given = units(r"C:\marker\marker.txt");
        let refused = units(r"C:\marker\..\marker.txt");
        let ((), freed) = watch(marker, || {
            let path = WidePath::from_shell(&given).expect("a file's path");
            assert!(path.display_name().starts_with("marker"));
            assert!(WidePath::from_shell(&refused).is_none());
        });
        assert_eq!(freed, 0, "no block is freed with the path in it");
    }
}
