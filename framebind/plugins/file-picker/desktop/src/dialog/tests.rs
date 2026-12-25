//! The calls against a real Windows. Ignored by default: they read the machine's registry and
//! make the shell's dialog object. Run them on a Windows machine with
//! `cargo test -p framebind-plugin-file-picker-desktop --lib -- --include-ignored --skip by_hand`.
//! The tests in `by_hand` show the dialog and wait for a person.

use std::fs;
use std::io::Read;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::PluginError;
use framebind_plugin_file_picker::platform::{FilePickerEngine, PICK, PickerSource, Shown};
use framebind_test::plugin::half::HalfDriver;
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, RPC_E_CHANGED_MODE};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemAlloc,
    CoUninitialize,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_CREATED_NEW_KEY, REG_OPTION_VOLATILE, RegCloseKey,
    RegCreateKeyExW, RegDeleteKeyW,
};
use windows::Win32::UI::Shell::{
    FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
    FOS_PATHMUSTEXIST, FileOpenDialog, IFileOpenDialog,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetClassNameW};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};

use super::apartment::Apartment;
use super::chooser::ShellString;
use super::*;
use crate::filter::{MAX_CLASS_KEYS, MAX_KEY_UNITS, with_nul};
use crate::shell_source::CLOSED_BY_USER;
use crate::wide_path::MAX_PATH_UNITS;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// A folder of this test's own, removed with everything in it when it drops.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("framebind-picker-{}-{name}", std::process::id());
        // The path the file system knows it by, with `\\?\`, so any name can be made in it.
        let temp = fs::canonicalize(std::env::temp_dir()).expect("the temporary folder");
        let folder = Folder(temp.join(name));
        fs::create_dir(&folder.0).expect("a new folder");
        folder
    }

    /// A file of `bytes` named `name`, by the path the shell would give.
    fn file(&self, name: &[u16], bytes: &[u8]) -> WidePath {
        let path = self.0.join(std::ffi::OsString::from_wide(name));
        fs::write(&path, bytes).expect("the test's file");
        wide_path(&path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A failure leaves a folder in the temporary one and fails no test.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wide_path(path: &Path) -> WidePath {
    let path: Vec<u16> = path.as_os_str().encode_wide().collect();
    WidePath::from_shell(&path).expect("a file's path")
}

/// Puts this thread in the multithreaded apartment and takes it out again; false when it is in
/// another one.
fn can_be_multithreaded() -> bool {
    // SAFETY: no reserved pointer is passed, and the entry is taken back below, on this thread.
    let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if result.is_ok() {
        // SAFETY: one for the entry above.
        unsafe { CoUninitialize() };
    }
    result.is_ok()
}

/// Runs `test` on a thread of its own, whose apartment is nobody else's.
fn on_new_thread(test: impl FnOnce() + Send + 'static) {
    thread::spawn(test).join().expect("the test's thread");
}

#[test]
#[ignore = "enters COM apartments of this Windows"]
fn an_apartment_is_left_at_its_drop() {
    on_new_thread(|| {
        let outer = Apartment::enter().expect("a new thread");
        let inner = Apartment::enter().expect("the same kind again");
        drop(inner);
        assert!(!can_be_multithreaded(), "one entry is left");
        drop(outer);
        assert!(can_be_multithreaded(), "no entry is left");
    });
}

#[test]
#[ignore = "enters COM apartments of this Windows"]
fn an_apartment_is_left_by_a_panic() {
    on_new_thread(|| {
        let result = catch_unwind(AssertUnwindSafe(|| {
            choose_nothing(&|| panic!("before the dialog shows"))
        }));
        assert!(result.is_err());
        assert!(can_be_multithreaded());
    });
}

#[test]
#[ignore = "enters COM apartments of this Windows"]
fn a_thread_in_another_apartment_shows_no_dialog() {
    on_new_thread(|| {
        // SAFETY: no reserved pointer is passed, and the entry is taken back below.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        assert!(result.is_ok());
        let ending = choose_nothing(&|| panic!("no dialog is made"));
        assert_eq!(ending.err(), Some(RPC_E_CHANGED_MODE.0));
        // SAFETY: one for the entry above.
        unsafe { CoUninitialize() };
    });
}

fn choose_nothing(is_wanted: &dyn Fn() -> bool) -> Result<Zeroizing<Vec<u16>>, i32> {
    let filter = Filter {
        name: with_nul("text/plain"),
        patterns: with_nul("*.txt;*.text"),
    };
    chooser::choose(Some(&filter), is_wanted)
}

/// The dialog is made and takes its options and its filter; it does not show.
#[test]
#[ignore = "makes the shell's dialog object"]
fn a_dialog_that_is_not_wanted_does_not_show() {
    on_new_thread(|| {
        assert_eq!(choose_nothing(&|| false).err(), Some(CLOSED_BY_USER));
        assert!(can_be_multithreaded());
    });
}

#[test]
#[ignore = "makes the shell's dialog object"]
fn a_dialog_has_the_five_options() {
    on_new_thread(|| {
        let _apartment = Apartment::enter().expect("a new thread");
        // SAFETY: the thread is in an apartment, there is no outer object, and the class makes the
        // interface asked for.
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
                .expect("the dialog");
        chooser::set_up(&dialog, None).expect("the dialog takes its options");
        // SAFETY: the dialog is this thread's own.
        let options = unsafe { dialog.GetOptions() }.expect("the options");
        for (option, name) in [
            (FOS_FORCEFILESYSTEM, "files only"),
            (FOS_FILEMUSTEXIST, "the file exists"),
            (FOS_PATHMUSTEXIST, "the folder exists"),
            (FOS_NOCHANGEDIR, "the current folder stays"),
            (FOS_DONTADDTORECENT, "not in the recent documents"),
        ] {
            assert!(options.contains(option), "{name}");
        }
    });
}

/// `units` in a block of the COM task allocator, as the shell gives a string.
fn shell_text(units: &[u16]) -> PWSTR {
    // SAFETY: the call takes any size.
    let text: *mut u16 = unsafe { CoTaskMemAlloc(size_of_val(units)) }.cast();
    assert!(!text.is_null());
    // SAFETY: the block is new and has room for the units.
    unsafe { text.copy_from_nonoverlapping(units.as_ptr(), units.len()) };
    PWSTR(text)
}

#[test]
#[ignore = "uses this Windows' COM allocator"]
fn a_string_of_the_shell_is_copied_and_wiped() {
    let given = shell_text(&with_nul("secret"));
    // SAFETY: the string is new, ends in a NUL and is used by the guard alone from here.
    let mut text = unsafe { ShellString::new(given) };
    assert_eq!(*text.to_units(), units("secret"));
    text.wipe();
    assert_eq!(*text.to_units(), [0; 6]);

    // SAFETY: null is allowed.
    let none = unsafe { ShellString::new(PWSTR::null()) };
    assert!(none.to_units().is_empty());

    let mut long = vec![u16::from(b'a'); MAX_PATH_UNITS + 10];
    long.push(0);
    // SAFETY: as for the first.
    let text = unsafe { ShellString::new(shell_text(&long)) };
    // One unit too many, so `WidePath` refuses it.
    assert_eq!(text.to_units().len(), MAX_PATH_UNITS + 1);
}

/// What the shell answered, and the windows left on the thread it ran on.
struct Showing {
    ending: Result<Zeroizing<Vec<u16>>, i32>,
    windows_left: Vec<String>,
}

/// A source that shows the shell's own dialog and hands the test what came of it.
struct Probe {
    types: &'static [&'static str],
    /// Whether it waits for the pick's cancel before it shows the dialog.
    waits_for_cancel: bool,
    entered: Mutex<Sender<()>>,
    shown: Mutex<Sender<Showing>>,
}

impl PickerSource for Probe {
    fn show(&self, _types: &[&str], cancel: &PickCancel) -> Result<Shown, PluginError> {
        self.entered
            .lock()
            .unwrap()
            .send(())
            .expect("the test waits");
        if self.waits_for_cancel {
            let (cancelled_to, cancelled) = mpsc::channel();
            cancel.on_cancel(move || {
                let _ = cancelled_to.send(());
            });
            cancelled.recv_timeout(LONG).expect("the pick is cancelled");
        }
        let filter = Filter::of(self.types, &WindowsShell);
        let ending = WindowsShell.choose(filter.as_ref(), cancel);
        let windows_left = windows_of_this_thread();
        let showing = Showing {
            ending,
            windows_left,
        };
        self.shown
            .lock()
            .unwrap()
            .send(showing)
            .expect("the test waits");
        Ok(Shown::Closed)
    }
}

/// A hang guard only.
const LONG: Duration = Duration::from_secs(20);

/// Runs one pick through [`WindowsShell`] on a thread of a half's, cancelled before its dialog or
/// not at all. `wait` bounds the wait for its end.
fn show_dialog(types: &'static [&'static str], is_cancelled: bool, wait: Duration) -> Showing {
    let (entered_to, entered) = mpsc::channel();
    let (shown_to, shown) = mpsc::channel();
    let driver = HalfDriver::new(Arc::new(FilePickerEngine::new(Probe {
        types,
        waits_for_cancel: is_cancelled,
        entered: Mutex::new(entered_to),
        shown: Mutex::new(shown_to),
    })));
    let any_file = vec![1, 0, 0, 0, 0];
    let ticket = driver.call(PICK, any_file);
    entered.recv_timeout(LONG).expect("the pick starts");
    if is_cancelled {
        driver.cancel(&ticket);
    }
    shown.recv_timeout(wait).expect("the dialog ends")
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    /// `DWORD GetCurrentThreadId()` (`processthreadsapi.h`), whose feature of `windows` this crate
    /// does not turn on.
    safe fn GetCurrentThreadId() -> u32;
}

/// The classes of the windows this thread has. None may be left once a pick is over: the thread
/// then waits for calls and handles no messages, and a program that sends one to every window
/// would wait for it.
fn windows_of_this_thread() -> Vec<String> {
    /// # Safety
    ///
    /// `found` is the address of a `Vec<String>` that this call alone uses.
    unsafe extern "system" fn add(window: HWND, found: LPARAM) -> BOOL {
        let mut class = [0; 257];
        // SAFETY: the call takes any window, and cuts the name to the array.
        let len = unsafe { GetClassNameW(window, &mut class) };
        let class = String::from_utf16_lossy(&class[..usize::try_from(len).unwrap_or_default()]);
        // SAFETY: the caller's duty.
        unsafe { &mut *(found.0 as *mut Vec<String>) }.push(class);
        true.into()
    }
    let mut found: Vec<String> = Vec::new();
    // SAFETY: `add` is called on this thread before the call returns, with the address of `found`,
    // which lives past it and which nothing else uses meanwhile. False only says that there is
    // none.
    let _ = unsafe {
        EnumThreadWindows(
            GetCurrentThreadId(),
            Some(add),
            LPARAM((&raw mut found) as isize),
        )
    };
    found
}

#[test]
#[ignore = "makes the shell's dialog object"]
fn a_pick_cancelled_before_its_dialog_shows_none() {
    let showing = show_dialog(&[], true, LONG);
    assert_eq!(showing.ending.err(), Some(CLOSED_BY_USER));
    assert_eq!(showing.windows_left, Vec::<String>::new());
}

#[test]
#[ignore = "looks through this desktop's windows"]
fn a_program_with_no_window_has_no_owner() {
    // Its console, where it has one, is not taken for its window.
    assert_eq!(owner::app_window(), None);
}

fn type_of(extension: &str) -> Option<String> {
    registry::type_of(&units(extension)).map(|mime_type| mime_type.to_string())
}

/// A key of the user's own that this test made, removed when it drops. One that was there before is
/// left as it is.
struct UserKey(Option<HSTRING>);

impl UserKey {
    fn make(path: &str) -> UserKey {
        let name = HSTRING::from(path);
        let mut key = HKEY::default();
        let mut disposition = Default::default();
        // SAFETY: the name ends in a NUL and lives past the call; `key` and `disposition` are this
        // frame's. The key is gone at the next start of Windows, should its removal fail.
        let result = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &name,
                None,
                PCWSTR::null(),
                REG_OPTION_VOLATILE,
                KEY_WRITE,
                None,
                &raw mut key,
                Some(&raw mut disposition),
            )
        };
        assert_eq!(result, ERROR_SUCCESS);
        // SAFETY: the call above opened the key, and nothing else closes it.
        assert_eq!(unsafe { RegCloseKey(key) }, ERROR_SUCCESS);
        UserKey((disposition == REG_CREATED_NEW_KEY).then_some(name))
    }
}

impl Drop for UserKey {
    fn drop(&mut self) {
        if let Some(name) = &self.0 {
            // SAFETY: the name ends in a NUL and lives past the call, which removes no key that
            // has another below it.
            let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, name) };
        }
    }
}

/// A program installed for one user adds such a key without a type.
#[test]
#[ignore = "adds a key to this user's registry and removes it"]
fn a_users_own_key_does_not_hide_the_machines_type() {
    // Dropped in the other order: the key below goes first.
    let _extension = UserKey::make(r"Software\Classes\.txt");
    let _programs = UserKey::make(r"Software\Classes\.txt\OpenWithProgids");
    assert_eq!(type_of(".txt").as_deref(), Some("text/plain"));
}

#[test]
#[ignore = "reads this machine's registry"]
fn the_registry_knows_the_usual_types() {
    assert_eq!(type_of(".txt").as_deref(), Some("text/plain"));
    assert_eq!(type_of(".TXT").as_deref(), Some("text/plain"));
    assert_eq!(type_of(".framebind-no-such-type"), None);
    assert_eq!(type_of(&format!(".{}", "a".repeat(MAX_KEY_UNITS))), None);
    assert_eq!(registry::extension_of("image/no-such-type"), None);
    let filter = Filter::of(&["image/jpeg"], &WindowsShell).expect("a filter");
    let patterns = String::from_utf16_lossy(&filter.patterns);
    assert!(patterns.contains("*.jpg"), "{patterns}");
}

#[test]
#[ignore = "reads this machine's registry"]
fn the_registrys_keys_have_an_end() {
    let end = (0..MAX_CLASS_KEYS).find(|index| match registry::class_key_at(*index) {
        ClassKey::Named(_) => false,
        ClassKey::End => true,
        ClassKey::Unreadable => panic!("key {index} is read"),
    });
    assert!(end.is_some_and(|count| count > 0), "{end:?}");
}

#[test]
#[ignore = "makes files in this machine's temporary folder"]
fn a_regular_file_is_read_whatever_its_name() {
    let folder = Folder::new("names");
    let long = "l".repeat(200);
    let deep = folder.0.join(&long).join(&long);
    fs::create_dir_all(&deep).expect("a deep folder");
    for name in [
        units("plain.txt"),
        units("ends with a dot."),
        units("NUL"),
        vec![0xd800, 0x61],
        units(&format!(r"{long}\{long}\deep.txt")),
    ] {
        let path = folder.file(&name, b"hello");
        let mut file = file::open(&path).expect("the file opens");
        assert!(file.is_regular);
        assert_eq!(file.size, 5);
        let mut bytes = Vec::new();
        file.bytes
            .read_to_end(&mut bytes)
            .expect("the file is read");
        assert_eq!(bytes, b"hello");
    }
}

#[test]
#[ignore = "makes files in this machine's temporary folder"]
fn a_folder_and_a_missing_file_do_not_open() {
    let folder = Folder::new("others");
    assert!(file::open(&wide_path(&folder.0)).is_err());
    assert!(file::open(&wide_path(&folder.0.join("missing"))).is_err());
}

/// Each shows the dialog and waits for a person. Run one at a time:
/// `cargo test -p framebind-plugin-file-picker-desktop --lib -- --ignored by_hand --test-threads=1`.
mod by_hand {
    use super::*;

    /// How long a person has.
    const PERSON: Duration = Duration::from_secs(600);

    #[test]
    #[ignore = "a person chooses a .txt file"]
    fn choose_a_text_file() {
        let showing = show_dialog(&["text/plain"], false, PERSON);
        let path = showing.ending.expect("a file is chosen");
        let path = WidePath::from_shell(&path).expect("a file's path");
        assert!(file::open(&path).expect("the file opens").is_regular);
        assert_eq!(showing.windows_left, Vec::<String>::new());
    }

    #[test]
    #[ignore = "a person closes the dialog with Escape"]
    fn close_with_escape() {
        let showing = show_dialog(&[], false, PERSON);
        assert_eq!(showing.ending.err(), Some(CLOSED_BY_USER));
        assert_eq!(showing.windows_left, Vec::<String>::new());
    }
}
