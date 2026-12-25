//! The read of a picked path, by the engine as in a pick.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use framebind_core::plugin::{HalfCall, HalfReply, PlatformHalf, PluginError};
use framebind_plugin_file_picker::MAX_PICKED_FILE_BYTES;
use framebind_plugin_file_picker::platform::{
    ErrorCode, FilePickerEngine, PICK, PickCancel, PickedItem, PickerSource, Shown,
};
use framebind_test::free_spy::watch;
use framebind_test::plugin::half::HalfDriver;

use super::super::file::{MAX_GLOBS_BYTES, PortalItem};
use super::fixture::TestFolder;
use super::{ANY_FILE, Reply, file_of};
use crate::picked_path::PickedPath;

/// A picker whose user picks this path at once.
struct Picks {
    path: Mutex<Option<PickedPath>>,
    globs: PathBuf,
}

impl PickerSource for Picks {
    fn show(&self, _types: &[&str], _cancel: &PickCancel) -> Result<Shown, PluginError> {
        let mut path = self.path.lock().unwrap_or_else(PoisonError::into_inner);
        let path = path.take().expect("one pick a picker");
        let globs = self.globs.clone();
        let item: Box<dyn PickedItem> = Box::new(PortalItem { path, globs });
        Ok(Shown::Picked(item))
    }
}

/// The URI of `path`, with every byte but a slash encoded.
fn uri_of(path: &Path) -> String {
    let mut uri = "file://".to_owned();
    for byte in path.as_os_str().as_bytes() {
        if *byte == b'/' {
            uri.push('/');
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// The answer of a pick of `path`, its type by the list in `globs`.
fn read_typed(path: &Path, globs: &Path) -> Result<Vec<u8>, PluginError> {
    let picks = Picks {
        path: Mutex::new(PickedPath::from_uri(&uri_of(path))),
        globs: globs.to_owned(),
    };
    let driver = HalfDriver::new(Arc::new(FilePickerEngine::new(picks)));
    driver.call(PICK, ANY_FILE.to_vec()).answer()
}

fn read(path: &Path) -> Result<Vec<u8>, PluginError> {
    read_typed(path, Path::new("/nowhere"))
}

fn picked(name: &str, mime_type: &str, bytes: &[u8]) -> Reply {
    Reply {
        name: name.to_owned(),
        mime_type: mime_type.to_owned(),
        bytes: bytes.to_vec(),
    }
}

const NO_TYPE: &str = "application/octet-stream";

#[test]
fn a_regular_file_is_read() {
    let folder = TestFolder::new("regular");
    let path = folder.file("a b.txt", b"hello");
    let reply = read(&path).expect("the file is read");
    assert_eq!(file_of(&reply), Some(picked("a b.txt", NO_TYPE, b"hello")));
    // A link the user picked is the file it leads to, under its own name.
    let link = folder.0.join("link.txt");
    symlink(&path, &link).expect("a link");
    let reply = read(&link).expect("the file is read");
    assert_eq!(file_of(&reply), Some(picked("link.txt", NO_TYPE, b"hello")));
    let reply = read(&folder.file("empty", b"")).expect("the file is read");
    assert_eq!(file_of(&reply), Some(picked("empty", NO_TYPE, b"")));
}

#[test]
fn a_picks_copies_of_the_path_are_wiped() {
    let marker = "marker-file";
    let folder = TestFolder::new("wiped");
    folder.file(marker, b"x");
    // The path's bytes are encoded, so the URI is no copy of the marker.
    let uri = uri_of(&folder.0.join(marker));
    let missing = uri_of(&folder.0.join("missing").join(marker));
    for (uri, is_read) in [(uri, true), (missing, false)] {
        let (answer_to, answer) = mpsc::channel();
        let reply = HalfReply::new(
            1,
            true,
            Arc::default(),
            Arc::new(move |_, result| {
                let _ = answer_to.send(result);
            }),
        );
        let call = HalfCall::new(1, PICK, true, ANY_FILE.to_vec(), reply);
        // The driver's threads are not watched, so the engine runs on this one.
        let ((), freed) = watch(marker, || {
            let picks = Picks {
                path: Mutex::new(PickedPath::from_uri(&uri)),
                globs: PathBuf::from("/nowhere"),
            };
            FilePickerEngine::new(picks).call(call);
        });
        assert_eq!(freed, 0, "no block is freed with the name in it");
        let answer = answer.try_recv().expect("the engine answered");
        assert_eq!(answer.is_ok(), is_read);
    }
}

#[test]
fn a_name_that_is_not_utf8_opens() {
    let folder = TestFolder::new("bytes");
    let path = folder.0.join(OsStr::from_bytes(b"r\xe9sum\xe9.txt"));
    fs::write(&path, b"latin").expect("Linux takes any name");
    let reply = read(&path).expect("the file is read");
    let name = "r\u{fffd}sum\u{fffd}.txt";
    assert_eq!(file_of(&reply), Some(picked(name, NO_TYPE, b"latin")));
}

#[test]
fn what_is_no_regular_file_is_refused() {
    let folder = TestFolder::new("other");
    let pipe = folder.0.join("pipe");
    let made = Command::new("mkfifo").arg(&pipe).status();
    assert!(made.expect("mkfifo runs").success());
    let link = folder.0.join("link");
    symlink(&pipe, &link).expect("a link");
    let dangling = folder.0.join("dangling");
    symlink(folder.0.join("nothing"), &dangling).expect("a link");
    let socket = folder.0.join("socket");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).expect("a socket");
    for path in [
        &pipe,
        &link,
        &dangling,
        &socket,
        &folder.0,
        &folder.0.join("missing"),
        Path::new("/dev/null"),
        Path::new("/dev/zero"),
    ] {
        // A pipe opened to wait for its writer would hold the call past the driver's guard.
        let answer = read(path);
        assert_eq!(answer, Err(ErrorCode::Unreadable.into()), "{path:?}");
    }
}

#[test]
fn a_file_over_the_cap_is_refused() {
    let folder = TestFolder::new("large");
    let path = folder.0.join("large.bin");
    let file = File::create(&path).expect("a file");
    // All holes: it takes no room on the disk.
    file.set_len(MAX_PICKED_FILE_BYTES as u64 + 1)
        .expect("a length");
    assert_eq!(read(&path), Err(ErrorCode::TooLarge.into()));
}

#[test]
fn the_type_comes_from_the_list() {
    let folder = TestFolder::new("types");
    let globs = folder.file("globs2", b"50:text/plain:*.txt\n50:image/png:*.png\n");
    let type_in = |name: &str, globs: &Path| {
        let reply = read_typed(&folder.file(name, b"x"), globs).expect("the file is read");
        file_of(&reply).expect("a file").mime_type
    };
    assert_eq!(type_in("a.TXT", &globs), "text/plain");
    assert_eq!(type_in("a.other", &globs), NO_TYPE);
    assert_eq!(type_in("a.txt", &folder.0.join("missing")), NO_TYPE);
    assert_eq!(type_in("a.txt", &folder.0), NO_TYPE, "a folder is no list");
}

#[test]
fn only_the_lists_first_mebibyte_is_read() {
    let folder = TestFolder::new("bound");
    let bound = usize::try_from(MAX_GLOBS_BYTES).expect("1 MiB");
    let line = b"50:text/plain:*.txt";
    let cut = b"50:text/x-cut:*.cutoff";
    // The last whole line within the bound, then one that the bound cuts to `*.cut`.
    let kept = cut.len() - "off".len();
    let mut list = vec![b'#'; bound - kept - line.len() - 2];
    list.push(b'\n');
    list.extend_from_slice(line);
    list.push(b'\n');
    list.extend_from_slice(cut);
    list.extend_from_slice(b"\n50:text/x-late:*.late\n");
    let globs = folder.file("globs2", &list);
    for (name, mime_type) in [
        ("a.txt", "text/plain"),
        ("a.cut", NO_TYPE),
        ("a.cutoff", NO_TYPE),
        ("a.late", NO_TYPE),
    ] {
        let reply = read_typed(&folder.file(name, b"x"), &globs).expect("the file is read");
        let picked = file_of(&reply).expect("a file");
        assert_eq!(picked.mime_type, mime_type, "{name}");
    }
}
