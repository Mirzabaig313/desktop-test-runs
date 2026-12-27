//! The names the Windows half refuses, on every machine, and its opens on a real Windows.

#[cfg(windows)]
use framebind_core::image::ImageError;

use super::names::{is_refused_part, is_refused_path};
#[cfg(windows)]
use crate::files::tests::{Scratch, read, write_file};

#[test]
fn a_plain_drive_path_passes() {
    for path in [
        r"C:\x.png",
        "C:/Users/me/x.png",
        r"z:\a\b/c.png",
        r"C:\\a\\x.png",
        r"C:\.config\..a\x..png",
        r"C:\COM10\LPT.d\CONSOLE.png",
        "C:\\\u{e9}t\u{e9}\\\u{1f600}.png",
        r"C:\PROGRA~1\x.png",
        r"C:\",
    ] {
        assert!(!is_refused_path(path), "{path}");
    }
}

/// A path that Windows completes from a working folder, which may be on a share.
#[test]
fn a_path_without_its_drive_is_refused() {
    for path in [
        "",
        "C",
        "C:",
        "C:x",
        r"C:..\x",
        r"\x",
        "/x",
        "x",
        "1:/x",
        "\u{e9}:/x",
        " C:/x",
    ] {
        assert!(is_refused_path(path), "{path}");
    }
}

#[test]
fn a_climb_is_refused() {
    for path in [r"C:\..\x", "C:/a/../x", r"C:\a\..", r"C:\.\x", r"C:\...\x"] {
        assert!(is_refused_path(path), "{path}");
    }
}

#[test]
fn a_device_name_is_refused() {
    for part in [
        "CON",
        "con",
        "PRN",
        "AUX",
        "NUL",
        "NUL.txt",
        "nul.tar.gz",
        "NUL .txt",
        "CONIN$",
        "conout$",
        "COM1",
        "com9.png",
        "COM0",
        "LPT1",
        "lpt3.x",
        "COM\u{b9}",
        "LPT\u{b2}.png",
        "com\u{b3}",
    ] {
        assert!(is_refused_part(part), "{part}");
        assert!(is_refused_path(&format!(r"C:\{part}")), "{part}");
        assert!(is_refused_path(&format!("C:/{part}/x.png")), "{part}");
    }
    for part in [
        "CONS",
        "NULL",
        "COM",
        "COM10",
        "LPTX",
        "xNUL",
        "a.NUL",
        "COM\u{e9}",
        "",
        "\u{e9}\u{e9}",
    ] {
        assert!(!is_refused_part(part), "{part}");
    }
}

#[test]
fn a_stream_name_is_refused() {
    for path in [
        r"C:\a.png:stream",
        "C:/a.png::$DATA",
        r"C:\a:b\x.png",
        r"C:\C:\x.png",
    ] {
        assert!(is_refused_path(path), "{path}");
    }
}

#[test]
fn a_dropped_ending_is_refused() {
    for path in [
        r"C:\a.png.",
        r"C:\a.png ",
        r"C:\a \x.png",
        "C:/a./x.png",
        r"C:\a.png. .",
    ] {
        assert!(is_refused_path(path), "{path}");
    }
}

#[test]
fn a_character_no_name_holds_is_refused() {
    for c in ['<', '>', '"', '|', '?', '*', '\n', '\u{1}', '\u{1f}'] {
        assert!(is_refused_path(&format!(r"C:\a{c}.png")), "{c:?}");
    }
}

/// Windows only.
#[cfg(windows)]
#[test]
fn a_drive_path_is_read_with_either_separator() {
    let scratch = Scratch::new("drive-path");
    let path = scratch.path("picture.png");
    write_file(&path, b"encoded picture");
    let slashes = path.to_str().expect("UTF-8").replace('\\', "/");
    for path in [path.as_path(), slashes.as_ref()] {
        let bytes = read(path, 1024).expect("read");
        assert_eq!(bytes.as_slice(), b"encoded picture");
    }
}

/// This machine's own share of the drive holds the file too. Windows only.
#[cfg(windows)]
#[test]
fn a_file_on_a_share_is_refused() {
    let scratch = Scratch::new("share");
    let path = scratch.path("picture.png");
    write_file(&path, b"encoded picture");
    let on_drive = path.to_str().expect("UTF-8").replace('\\', "/");
    assert_eq!(on_drive.as_bytes()[1], b':', "a drive path");
    let share = format!("//localhost/{}${}", &on_drive[..1], &on_drive[2..]);
    assert_eq!(read(share.as_ref(), 1024), Err(ImageError::Io));
    // A reader that opened it would read the picture, where the share lets this account in.
    if std::fs::metadata(&share).is_err() {
        eprintln!("the drive's share is closed to this account: this run shows less");
    }
}

/// The names that Windows itself would take for the picture, for its stream or for a device.
/// Windows only.
#[cfg(windows)]
#[test]
fn another_name_of_a_file_is_refused() {
    let scratch = Scratch::new("other-names");
    write_file(&scratch.path("picture.png"), b"encoded picture");
    for name in ["picture.png.", "picture.png ", "picture.png::$DATA", "NUL"] {
        let answer = read(&scratch.path(name), 1024);
        assert_eq!(answer, Err(ImageError::Io), "{name}");
    }
}
