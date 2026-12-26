use framebind_test::free_spy::watch;

use super::{MAX_URI_BYTES, PickedPath};

fn path_of(uri: &str) -> Option<Vec<u8>> {
    PickedPath::from_uri(uri).map(|path| path.as_bytes().to_vec())
}

#[test]
fn a_local_uri_is_its_path() {
    for (uri, path) in [
        ("file:///home/a/report.pdf", &b"/home/a/report.pdf"[..]),
        ("file:///a%20b/100%25.txt", b"/a b/100%.txt"),
        ("file:///r%C3%A9sum%c3%a9.txt", "/résumé.txt".as_bytes()),
        ("file:///résumé 1.txt", "/résumé 1.txt".as_bytes()),
        ("file:///%FF%fe.bin", b"/\xff\xfe.bin"),
        ("file:///a%23b%3Fc", b"/a#b?c"),
        ("file:///doc/1f/a..b", b"/doc/1f/a..b"),
        ("file:///...", b"/..."),
    ] {
        assert_eq!(path_of(uri).as_deref(), Some(path), "{uri}");
    }
}

#[test]
fn any_other_uri_is_refused() {
    for uri in [
        "",
        "/etc/hosts",
        "file:",
        "file:/etc/hosts",
        "file://",
        "file://host/etc/hosts",
        "file://localhost/etc/hosts",
        "file://etc",
        "file://%2Fetc/hosts",
        "FILE:///etc/hosts",
        "http:///etc/hosts",
        "https://example.com/a",
        "sftp:///a",
        " file:///a",
        // A NUL, and what is no percent-encoding.
        "file:///a%00b",
        "file:///a\0b",
        "file:///a%",
        "file:///a%2",
        "file:///a%zz",
        "file:///a%+1",
        // A slash is in no file's name.
        "file:///a%2Fb",
        "file:///a%2fb",
        // A query and a fragment are not the path's.
        "file:///a?b",
        "file:///a#b",
        // Out of the folder, plain and encoded.
        "file:///home/../etc/hosts",
        "file:///home/%2e%2E/etc/hosts",
        "file:///home/..",
        "file:///..",
        // No file's name.
        "file:///",
        "file:///home/",
        "file:///home/.",
    ] {
        assert_eq!(path_of(uri), None, "{uri}");
    }
}

#[test]
fn a_uri_has_a_longest_length() {
    let longest = format!("file:///{}", "a".repeat(MAX_URI_BYTES - "file:///".len()));
    assert!(path_of(&longest).is_some());
    assert_eq!(path_of(&(longest + "a")), None);
}

#[test]
fn a_name_shows_what_is_not_utf8() {
    for (uri, name, shown) in [
        ("file:///a/b.txt", &b"b.txt"[..], "b.txt"),
        ("file:///r%C3%A9.txt", "ré.txt".as_bytes(), "ré.txt"),
        ("file:///a/%FFb%FE", b"\xffb\xfe", "\u{fffd}b\u{fffd}"),
        ("file:///%FF%FF", b"\xff\xff", "\u{fffd}\u{fffd}"),
    ] {
        let path = PickedPath::from_uri(uri).expect("a local file");
        assert_eq!(path.file_name(), name);
        assert_eq!(path.display_name().as_str(), shown);
    }
}

#[test]
fn a_shown_name_never_reallocates() {
    // A `String` that grows frees its old block unwiped. Each byte here becomes three.
    let path = PickedPath::from_uri(&format!("file:///{}", "%FF".repeat(255)));
    let path = path.expect("a local file");
    let shown = path.display_name();
    assert_eq!((shown.len(), shown.capacity()), (255 * 3, 255 * 3));
}

#[test]
fn the_path_and_its_name_are_wiped() {
    // Encoded, so the URI is no copy of the marker.
    let marker = "marker-folder";
    let uri = |rest: &str| {
        let folder: String = marker.bytes().map(|byte| format!("%{byte:02X}")).collect();
        format!("file:///{folder}{rest}")
    };
    let (picked, refused) = (uri("/%FF") + &uri("")["file://".len()..], uri("/../a"));
    let ((), freed) = watch(marker, || {
        let path = PickedPath::from_uri(&picked).expect("a local file");
        assert!(path.display_name().ends_with(marker));
        assert!(PickedPath::from_uri(&refused).is_none());
    });
    assert_eq!(freed, 0, "no block is freed with the path in it");
}

#[test]
fn debug_hides_the_path() {
    let path = PickedPath::from_uri("file:///home/secret.txt").expect("a local file");
    assert_eq!(format!("{path:?}"), "PickedPath { len: 16 }");
}
