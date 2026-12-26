//! The source over a fake system, run by the driver as a host runs a half.

use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_plugin_file_picker::MAX_PICKED_FILE_BYTES;
use framebind_plugin_file_picker::platform::{FilePickerEngine, PICK};
use framebind_test::plugin::half::HalfDriver;

use super::*;
use crate::filter::ClassKey;

/// A hang guard only: every wait ends by the event it waits for.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// The answer of a dialog the user closed.
const CLOSED: [u8; 2] = [1, 0];

/// How the fake dialog ends: the shell's path, or the failed call's `HRESULT`.
type Ending = Result<Vec<u16>, i32>;

/// What the fake system opens, by the path it is asked for.
struct FakeFile {
    path: Vec<u16>,
    is_regular: bool,
    size: u64,
    bytes: Vec<u8>,
}

/// A system whose dialog says that it shows and then waits for its ending from the test.
struct FakeShell {
    shown: Mutex<Sender<Option<String>>>,
    endings: Mutex<Receiver<Ending>>,
    file: Option<FakeFile>,
    /// How many paths it was asked to open.
    opened: AtomicUsize,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Classes for FakeShell {
    fn key_at(&self, index: u32) -> ClassKey {
        match index {
            0 => ClassKey::Named(units(".txt")),
            _ => ClassKey::End,
        }
    }

    fn type_of(&self, extension: &[u16]) -> Option<Zeroizing<String>> {
        (extension == units(".txt")).then(|| Zeroizing::new("Text/Plain".to_owned()))
    }

    fn extension_of(&self, _mime_type: &str) -> Option<Vec<u16>> {
        None
    }
}

impl Shell for FakeShell {
    fn choose(
        &self,
        filter: Option<&Filter>,
        cancel: &PickCancel,
    ) -> Result<Zeroizing<Vec<u16>>, i32> {
        if cancel.is_cancelled() {
            return Err(CLOSED_BY_USER);
        }
        let patterns = filter.map(|filter| String::from_utf16_lossy(&filter.patterns));
        lock(&self.shown).send(patterns).expect("the test waits");
        let ending = lock(&self.endings).recv_timeout(HANG_GUARD);
        ending
            .expect("the test ends the dialog")
            .map(Zeroizing::new)
    }

    fn open(&self, path: &WidePath) -> io::Result<OpenedFile> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        let file = self
            .file
            .as_ref()
            .filter(|file| path.with_nul() == file.path)
            .ok_or(io::ErrorKind::NotFound)?;
        Ok(OpenedFile {
            is_regular: file.is_regular,
            size: file.size,
            bytes: Box::new(Cursor::new(file.bytes.clone())),
        })
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// A half over a fake system, and the test's ends of its dialog.
struct Rig {
    driver: HalfDriver,
    shell: Arc<FakeShell>,
    shown: Receiver<Option<String>>,
    end: Sender<Ending>,
}

impl Rig {
    fn new(file: Option<FakeFile>) -> Rig {
        let (shown_to, shown) = mpsc::channel();
        let (end, endings) = mpsc::channel();
        let source = ShellSource::new(FakeShell {
            shown: Mutex::new(shown_to),
            endings: Mutex::new(endings),
            file,
            opened: AtomicUsize::new(0),
        });
        let shell = Arc::clone(&source.shell);
        Rig {
            driver: HalfDriver::new(Arc::new(FilePickerEngine::new(source))),
            shell,
            shown,
            end,
        }
    }

    fn wait_shown(&self) -> Option<String> {
        self.shown
            .recv_timeout(HANG_GUARD)
            .expect("the dialog shows")
    }

    /// The answer of a pick whose dialog ends with `ending`.
    fn pick(&self, ending: Ending) -> Result<Vec<u8>, PluginError> {
        let ticket = self.driver.call(PICK, request(&[]));
        self.wait_shown();
        self.end.send(ending).expect("the dialog waits");
        ticket.answer()
    }

    fn opened(&self) -> usize {
        self.shell.opened.load(Ordering::SeqCst)
    }
}

/// A request for `types`.
fn request(types: &[&str]) -> Vec<u8> {
    let len = |len: usize| u32::try_from(len).expect("short").to_le_bytes();
    let mut request = vec![1];
    request.extend(len(types.len()));
    for each in types {
        request.extend(len(each.len()));
        request.extend(each.as_bytes());
    }
    request
}

/// The reply of a file.
fn picked(name: &str, mime_type: &str, bytes: &[u8]) -> Vec<u8> {
    let len = |len: usize| u32::try_from(len).expect("short").to_le_bytes();
    let mut reply = vec![1, 1];
    for text in [name, mime_type] {
        reply.extend(len(text.len()));
        reply.extend(text.as_bytes());
    }
    reply.extend(len(bytes.len()));
    reply.extend(len(bytes.len()));
    reply.extend(bytes);
    reply
}

fn unreadable() -> Result<Vec<u8>, PluginError> {
    Err(ErrorCode::Unreadable.into())
}

fn note() -> FakeFile {
    FakeFile {
        path: units("\\\\?\\C:\\folder\\note.txt\0"),
        is_regular: true,
        size: 5,
        bytes: b"hello".to_vec(),
    }
}

#[test]
fn a_picked_file_is_read() {
    let rig = Rig::new(Some(note()));
    let answer = rig.pick(Ok(units(r"C:\folder\note.txt")));
    assert_eq!(answer, Ok(picked("note.txt", "text/plain", b"hello")));
}

#[test]
fn a_file_of_no_known_type_is_bytes() {
    // The fake knows `.txt` only as it is written; the registry takes either case.
    let rig = Rig::new(Some(FakeFile {
        path: units("\\\\?\\C:\\folder\\note.TXT\0"),
        ..note()
    }));
    let answer = rig.pick(Ok(units(r"C:\folder\note.TXT")));
    let expected = picked("note.TXT", "application/octet-stream", b"hello");
    assert_eq!(answer, Ok(expected));
}

#[test]
fn a_name_that_is_not_text_is_shown_replaced_and_its_file_read() {
    let named = |folder: &str, end: &[u16]| [&units(folder), &[0xd800, 0x61][..], end].concat();
    let rig = Rig::new(Some(FakeFile {
        path: named(r"\\?\C:\", &[0]),
        ..note()
    }));
    let answer = rig.pick(Ok(named(r"C:\", &[])));
    let expected = picked("\u{fffd}a", "application/octet-stream", b"hello");
    assert_eq!(answer, Ok(expected));
}

#[test]
fn the_types_reach_the_dialog_as_a_filter() {
    let rig = Rig::new(None);
    for (types, patterns) in [
        (&["text/plain"][..], Some("*.txt\0")),
        (&["text/*"], Some("*.txt\0")),
        (&["image/png", "text/plain"], None),
        (&["*/*"], None),
        (&[], None),
    ] {
        let ticket = rig.driver.call(PICK, request(types));
        assert_eq!(rig.wait_shown().as_deref(), patterns, "{types:?}");
        rig.end.send(Err(CLOSED_BY_USER)).expect("the dialog waits");
        assert_eq!(ticket.answer(), Ok(CLOSED.to_vec()));
    }
}

#[test]
fn a_dialog_that_ends_without_a_file_answers_by_its_code() {
    let rig = Rig::new(Some(note()));
    assert_eq!(rig.pick(Err(CLOSED_BY_USER)), Ok(CLOSED.to_vec()));
    assert_eq!(rig.pick(Err(NO_DIALOG)), Err(PluginError::Missing));
    // E_FAIL, RPC_E_CHANGED_MODE, E_OUTOFMEMORY, and ERROR_CANCELLED as no HRESULT.
    for code in [0x8000_4005_u32, 0x8001_0106, 0x8007_000e, 1223] {
        assert_eq!(rig.pick(Err(code.cast_signed())), unreadable(), "{code:#x}");
    }
    assert_eq!(rig.opened(), 0);
}

#[test]
fn a_path_that_names_no_file_is_not_opened() {
    let rig = Rig::new(Some(note()));
    for path in [
        r"\\.\pipe\name",
        r"\\server\pipe\name",
        r"C:\folder\",
        "note.txt",
        "",
    ] {
        assert_eq!(rig.pick(Ok(units(path))), unreadable(), "{path}");
    }
    assert_eq!(rig.opened(), 0);
}

#[test]
fn an_opened_file_that_is_not_regular_is_refused() {
    let rig = Rig::new(Some(FakeFile {
        is_regular: false,
        ..note()
    }));
    assert_eq!(rig.pick(Ok(units(r"C:\folder\note.txt"))), unreadable());
    assert_eq!(rig.opened(), 1);
}

#[test]
fn a_file_that_cannot_be_opened_is_unreadable() {
    let rig = Rig::new(None);
    assert_eq!(rig.pick(Ok(units(r"C:\folder\note.txt"))), unreadable());
}

#[test]
fn an_opened_files_size_over_the_cap_refuses_it() {
    let rig = Rig::new(Some(FakeFile {
        size: MAX_PICKED_FILE_BYTES as u64 + 1,
        ..note()
    }));
    let answer = rig.pick(Ok(units(r"C:\folder\note.txt")));
    // Five bytes would have been read: the size alone refuses the file.
    assert_eq!(answer, Err(ErrorCode::TooLarge.into()));
}

#[test]
fn a_cancelled_dialog_stays_and_holds_the_place_until_it_is_closed() {
    let rig = Rig::new(Some(note()));
    let first = rig.driver.call(PICK, request(&[]));
    rig.wait_shown();
    rig.driver.cancel(&first);
    // The hook returns while the dialog is up.
    rig.driver.wait_for_hooks();
    let second = rig.driver.call(PICK, request(&[]));
    assert_eq!(second.answer(), Err(ErrorCode::Busy.into()));

    // The user picks a file in it all the same: nobody reads it.
    let path = Ok(units(r"C:\folder\note.txt"));
    rig.end.send(path.clone()).expect("the dialog waits");
    rig.driver.wait_for_calls();
    assert_eq!(first.try_answer(), None);
    assert_eq!(rig.opened(), 0);

    assert_eq!(
        rig.pick(path),
        Ok(picked("note.txt", "text/plain", b"hello"))
    );
}

#[test]
fn a_close_returns_while_the_dialog_is_up() {
    let rig = Rig::new(None);
    let ticket = rig.driver.call(PICK, request(&[]));
    rig.wait_shown();
    rig.driver.close();
    rig.driver.wait_for_hooks();
    assert_eq!(ticket.answer(), Err(PluginError::HostGone));
    rig.end.send(Err(CLOSED_BY_USER)).expect("the dialog waits");
    rig.driver.wait_for_calls();
}
