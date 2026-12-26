//! The coordinated read of real files in a folder of the test's own, through the half with the
//! fake picker.

use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use block2::RcBlock;
use framebind_core::plugin::PluginError;
use framebind_plugin_file_picker::MAX_PICKED_FILE_BYTES;
use framebind_plugin_file_picker::platform::{ErrorCode, PICK};
use framebind_test::plugin::half::{CallTicket, HalfDriver};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{
    NSFileCoordinator, NSFileCoordinatorReadingOptions, NSFileCoordinatorWritingOptions, NSString,
    NSURL, NSURLFileSizeKey,
};

use super::super::file::{UrlFile, open};
use crate::tests::fake::{Asked, FakeScreen};
use crate::tests::{LONG, Reply, coded, file_of, request};

/// A folder of one test, deleted with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("framebind-picker-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).expect("a new folder");
        Folder(path)
    }

    /// The path of a file named `name` that holds `bytes`.
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).expect("a new file");
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn url_of(path: &Path) -> Retained<NSURL> {
    NSURL::from_file_path(path).expect("a path of the test's")
}

/// The answer of a pick of `url`.
fn read(url: Retained<NSURL>) -> Result<Vec<u8>, PluginError> {
    let (_driver, ticket) = start_read(url);
    ticket.answer()
}

/// A pick whose user picked `url`; its read runs.
fn start_read(url: Retained<NSURL>) -> (HalfDriver, CallTicket) {
    let (screen, asked) = FakeScreen::new();
    let driver = HalfDriver::new(screen.half());
    let ticket = driver.call(PICK, request(&[]));
    assert!(matches!(asked.recv_timeout(LONG), Ok(Asked::Present(_))));
    screen.answer(0).picked(Box::new(UrlFile::new(url)));
    (driver, ticket)
}

#[test]
fn a_picked_file_is_read_in_place() {
    let folder = Folder::new();
    for (name, mime_type) in [
        ("résumé 1.txt", "text/plain"),
        ("a.png", "image/png"),
        ("no-type", "application/octet-stream"),
    ] {
        let path = folder.file(name, b"some bytes");
        let reply = read(url_of(&path)).expect("the file is read");
        let expected = Reply {
            name: name.to_owned(),
            mime_type: mime_type.to_owned(),
            bytes: b"some bytes".to_vec(),
        };
        assert_eq!(file_of(&reply), Some(expected));
    }
}

#[test]
fn a_link_reads_as_its_file() {
    let folder = Folder::new();
    let file = folder.file("file.txt", b"the linked bytes");
    let link = folder.0.join("link");
    symlink(&file, &link).expect("a link");
    let reply = file_of(&read(url_of(&link)).expect("the file is read")).expect("a file");
    assert_eq!(reply.name, "link");
    assert_eq!(reply.mime_type, "text/plain");
    assert_eq!(reply.bytes, b"the linked bytes");
}

#[test]
fn what_is_no_regular_file_is_refused() {
    let folder = Folder::new();
    let pipe = folder.0.join("pipe");
    let made = Command::new("/usr/bin/mkfifo").arg(&pipe).status();
    assert!(made.expect("mkfifo runs").success());
    let link = folder.0.join("link");
    symlink(&pipe, &link).expect("a link");
    let missing = folder.0.join("missing");
    // A page whose path is that of a file here.
    let file = folder.file("a.txt", b"bytes");
    let web = format!("https://example.com{}", file.to_str().expect("a path"));
    let web = NSURL::URLWithString(&NSString::from_str(&web));
    for url in [
        url_of(&folder.0),
        url_of(&pipe),
        url_of(&link),
        url_of(&missing),
        web.expect("a URL"),
    ] {
        assert_eq!(read(url), coded(ErrorCode::Unreadable));
    }
}

#[test]
fn the_size_is_the_one_at_the_read() {
    let folder = Folder::new();
    let path = folder.file("big.bin", b"");
    let over = u64::try_from(MAX_PICKED_FILE_BYTES).expect("a small number") + 1;
    let file = File::options().write(true).open(&path).expect("the file");
    file.set_len(over).expect("room for an empty file");
    assert_eq!(read(url_of(&path)), coded(ErrorCode::TooLarge));

    // The URL keeps the size it told once, until it is asked to forget it.
    let url = url_of(&path);
    let mut size: Option<Retained<AnyObject>> = None;
    // SAFETY: the value is not read, and the key is a constant of Foundation's.
    let asked = unsafe { url.getResourceValue_forKey_error(&mut size, NSURLFileSizeKey) };
    assert!(asked.is_ok() && size.is_some());
    file.set_len(3).expect("a shorter file");
    let reply = file_of(&read(url).expect("the file is read")).expect("a file");
    assert_eq!(reply.bytes, [0, 0, 0]);
}

/// Holds the coordinated write of a file until the sender tells, on a thread of its own.
fn hold_write(path: &Path) -> (Sender<()>, JoinHandle<()>) {
    let (go, go_from) = mpsc::channel::<()>();
    let (holds_to, holds) = mpsc::channel();
    let path = path.to_owned();
    let writer = thread::spawn(move || {
        NSFileCoordinator::new().coordinateWritingItemAtURL_options_error_byAccessor(
            &url_of(&path),
            NSFileCoordinatorWritingOptions::empty(),
            None,
            &RcBlock::new(move |_| {
                let _ = holds_to.send(());
                let _ = go_from.recv_timeout(LONG);
            }),
        );
    });
    holds.recv_timeout(LONG).expect("the write starts");
    (go, writer)
}

#[test]
fn a_read_waits_for_a_writer() {
    let folder = Folder::new();
    let path = folder.file("a.txt", b"old");
    let (go, writer) = hold_write(&path);
    let (url, entered, _counts) = CountingUrl::of(&path);
    let (driver, ticket) = start_read(url);
    entered.recv_timeout(LONG).expect("the read starts");
    // Many turns of the half, in which a read that does not wait would end.
    for _ in 0..50 {
        let second = driver.call(PICK, request(&[]));
        assert_eq!(second.answer(), coded(ErrorCode::Busy));
    }
    fs::write(&path, b"new").expect("the writer writes");
    go.send(()).expect("the writer waits");
    let reply = ticket.answer().expect("the file is read");
    assert_eq!(file_of(&reply).expect("a file").bytes, b"new");
    writer.join().expect("the writer ends");
}

#[test]
fn a_cancel_ends_a_stalled_read() {
    let folder = Folder::new();
    let path = folder.file("a.txt", b"bytes");
    let (go, writer) = hold_write(&path);
    let (url, entered, counts) = CountingUrl::of(&path);
    let (driver, ticket) = start_read(url);
    entered.recv_timeout(LONG).expect("the read starts");
    driver.cancel(&ticket);
    driver.wait_for_hooks();
    // The writer still holds the file.
    driver.wait_for_calls();
    assert_eq!(counts.balance(), (1, 1));
    go.send(()).expect("the writer waited all along");
    writer.join().expect("the writer ends");
}

#[test]
fn a_file_over_the_cap_is_not_waited_for() {
    // A held write stands for a file provider's download, which the coordinated read waits for.
    let folder = Folder::new();
    let path = folder.file("big.bin", b"");
    let over = u64::try_from(MAX_PICKED_FILE_BYTES).expect("a small number") + 1;
    let file = File::options().write(true).open(&path).expect("the file");
    file.set_len(over).expect("room for an empty file");
    let (go, writer) = hold_write(&path);
    assert_eq!(read(url_of(&path)), coded(ErrorCode::TooLarge));
    go.send(()).expect("the writer waited all along");
    writer.join().expect("the writer ends");
}

#[test]
fn a_link_put_there_late_is_not_followed() {
    let folder = Folder::new();
    let file = folder.file("a.txt", b"bytes");
    let link = folder.0.join("link");
    symlink(&file, &link).expect("a link");
    assert!(open(&url_of(&file)).is_ok());
    assert!(open(&url_of(&link)).is_err());
}

#[test]
fn a_cancel_before_the_wait_counts() {
    // The cancel can come between the read's hook and its wait. The header does not say what a
    // cancel with no call to end does; the half rests on what this shows.
    let folder = Folder::new();
    let path = folder.file("a.txt", b"bytes");
    let (go, writer) = hold_write(&path);
    let coordinator = NSFileCoordinator::new();
    coordinator.cancel();
    let (ran_to, ran) = mpsc::channel();
    coordinator.coordinateReadingItemAtURL_options_error_byAccessor(
        &url_of(&path),
        NSFileCoordinatorReadingOptions::WithoutChanges,
        None,
        &RcBlock::new(move |_| {
            let _ = ran_to.send(());
        }),
    );
    assert!(ran.try_recv().is_err(), "the read did not run");
    go.send(()).expect("the writer waited all along");
    writer.join().expect("the writer ends");
}

/// How often a URL's security scope was entered and left.
#[derive(Default)]
struct Counts {
    entered: AtomicUsize,
    left: AtomicUsize,
}

impl Counts {
    fn balance(&self) -> (usize, usize) {
        (
            self.entered.load(Ordering::SeqCst),
            self.left.load(Ordering::SeqCst),
        )
    }
}

struct Ivars {
    counts: Arc<Counts>,
    entered: Sender<()>,
    fails: bool,
}

define_class!(
    // SAFETY: the class adds nothing `NSURL` could miss: it is made by one of its initializers,
    // and changes three messages that keep their types. It does not implement `Drop`.
    #[unsafe(super(NSURL, NSObject))]
    #[name = "FramebindCountingUrl"]
    #[ivars = Ivars]
    struct CountingUrl;

    impl CountingUrl {
        #[unsafe(method(startAccessingSecurityScopedResource))]
        fn enter(&self) -> bool {
            self.ivars().counts.entered.fetch_add(1, Ordering::SeqCst);
            let _ = self.ivars().entered.send(());
            true
        }

        #[unsafe(method(stopAccessingSecurityScopedResource))]
        fn leave(&self) {
            self.ivars().counts.left.fetch_add(1, Ordering::SeqCst);
        }

        #[unsafe(method_id(lastPathComponent))]
        fn name(&self) -> Retained<NSString> {
            assert!(!self.ivars().fails, "a fault inside the read");
            NSString::from_str("counted")
        }
    }
);

impl CountingUrl {
    /// A URL of `path`, what tells that its scope is entered, and the counts.
    fn of(path: &Path) -> (Retained<NSURL>, Receiver<()>, Arc<Counts>) {
        CountingUrl::with_fault(path, false)
    }

    fn with_fault(path: &Path, fails: bool) -> (Retained<NSURL>, Receiver<()>, Arc<Counts>) {
        let counts = Arc::<Counts>::default();
        let (entered_to, entered) = mpsc::channel();
        let this = CountingUrl::alloc().set_ivars(Ivars {
            counts: Arc::clone(&counts),
            entered: entered_to,
            fails,
        });
        let path = NSString::from_str(path.to_str().expect("a path of the test's"));
        // SAFETY: an initializer of `NSURL`, which takes a string.
        let url: Retained<CountingUrl> =
            unsafe { msg_send![super(this), initFileURLWithPath: &*path] };
        (url.into_super(), entered, counts)
    }
}

#[test]
fn the_scope_is_left_on_every_path() {
    let folder = Folder::new();
    let path = folder.file("a.txt", b"bytes");
    let (url, _entered, counts) = CountingUrl::of(&path);
    let reply = file_of(&read(url).expect("the file is read")).expect("a file");
    assert_eq!(reply.name, "counted");
    assert_eq!(counts.balance(), (1, 1), "a read");

    let (url, _entered, counts) = CountingUrl::of(&folder.0.join("missing"));
    assert_eq!(read(url), coded(ErrorCode::Unreadable));
    assert_eq!(counts.balance(), (1, 1), "a failure");

    let (url, _entered, counts) = CountingUrl::with_fault(&path, true);
    assert_eq!(read(url), coded(ErrorCode::Unreadable));
    assert_eq!(counts.balance(), (1, 1), "a panic");
}
