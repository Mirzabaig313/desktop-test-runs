use std::cell::RefCell;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, Once, PoisonError};

use super::*;
use crate::testing::heap;

/// Stands in for a secret in a panic message. The hook must never print it.
const MARKER: &str = "marker-secret-4f1a9c";

thread_local! {
    static FIRST: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static SECOND: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn first_sink(line: &PanicLine) {
    FIRST.with(|lines| lines.borrow_mut().push(line.as_str().to_owned()));
}

fn second_sink(line: &PanicLine) {
    SECOND.with(|lines| lines.borrow_mut().push(line.as_str().to_owned()));
}

fn take(lines: &'static std::thread::LocalKey<RefCell<Vec<String>>>) -> Vec<String> {
    lines.with(|lines| std::mem::take(&mut *lines.borrow_mut()))
}

/// Runs `body` with the process's panic hook taken out, and puts it back when `body` ends, even
/// by a panic, which then goes on. A `Drop` guard cannot do this: `set_hook` panics on a
/// panicking thread, which aborts the process, so the panic is caught first and resumed after.
/// The caller holds the swap lock.
fn with_hook_taken_out<T>(body: impl FnOnce() -> T) -> T {
    let previous = panic::take_hook();
    let result = panic::catch_unwind(AssertUnwindSafe(body));
    panic::set_hook(previous);
    result.unwrap_or_else(|payload| panic::resume_unwind(payload))
}

/// [`with_hook_taken_out`] under a lock, so two tests take turns: the hook is process-wide. The
/// hook of the test binary stays the default one, which prints the messages of failing tests.
fn with_hook_swapped<T>(body: impl FnOnce() -> T) -> T {
    static SWAP: Mutex<()> = Mutex::new(());
    let _turn = SWAP.lock().unwrap_or_else(PoisonError::into_inner);
    with_hook_taken_out(body)
}

/// Runs `panicker` with the hook installed through [`install_in`] on a `Once` of its own, and
/// returns what the first sink received on this thread.
fn captured(panicker: impl FnOnce()) -> Vec<String> {
    with_hook_swapped(|| {
        take(&FIRST);
        install_in(&Once::new(), first_sink);
        let _ = panic::catch_unwind(AssertUnwindSafe(panicker));
        take(&FIRST)
    })
}

/// Checks that exactly one line came, that it holds no marker, and that it is the file name and
/// `line`. The marker check comes first and prints nothing of the lines, so a leak does not
/// reach the test output.
fn assert_only_the_location(lines: &[String], line: u32) {
    assert!(
        !lines.iter().any(|l| l.contains(MARKER)),
        "the hook printed the panic's message"
    );
    assert_eq!(lines, [format!("panic_at=tests.rs:{line}")]);
}

#[test]
fn the_line_names_the_file_and_line_only() {
    let line = panic_line(Some(("crates/framebind-text/src/edit.rs", 392)));
    assert_eq!(line.as_str(), "panic_at=edit.rs:392");
}

#[test]
fn a_windows_path_gives_its_file_name() {
    let line = panic_line(Some((r"C:\Users\someone\work\src\edit.rs", 9)));
    assert_eq!(line.as_str(), "panic_at=edit.rs:9");
}

#[test]
fn a_mod_file_keeps_its_folder() {
    let line = panic_line(Some(("crates/framebind-core/src/app/mod.rs", 42)));
    assert_eq!(line.as_str(), "panic_at=app/mod.rs:42");
}

#[test]
fn a_windows_mod_file_keeps_its_folder() {
    let line = panic_line(Some((r"C:\Users\someone\work\src\app\mod.rs", 9)));
    assert_eq!(line.as_str(), "panic_at=app/mod.rs:9");
}

#[test]
fn a_bare_mod_file_has_no_folder() {
    let line = panic_line(Some(("mod.rs", 1)));
    assert_eq!(line.as_str(), "panic_at=mod.rs:1");
}

#[test]
fn a_long_folder_is_cut_to_fit() {
    let path = format!("src/{}/mod.rs", "a".repeat(200));
    let line = panic_line(Some((&path, u32::MAX)));
    let text = line.as_str();
    assert_eq!(text.len(), MAX_LINE_BYTES);
    assert!(text.starts_with("panic_at=aaa"));
    assert!(
        text.ends_with("/mod.rs:4294967295"),
        "the file name and the line number are kept whole"
    );
}

#[test]
fn a_folder_cut_never_splits_a_character() {
    // Two- and four-byte characters: the room for a folder is odd, so a cut at the room's end
    // falls inside a two-byte character.
    for folder in ["é".repeat(100), "😀".repeat(100)] {
        let path = format!("src/{folder}/mod.rs");
        let line = panic_line(Some((&path, 7)));
        let text = line.as_str();
        assert_ne!(text, UNKNOWN_LINE, "the bytes are valid text");
        let folder_part = text
            .strip_prefix("panic_at=")
            .and_then(|rest| rest.strip_suffix("/mod.rs:7"))
            .expect("the prefix, the file name and the line number are kept");
        assert!(!folder_part.is_empty());
        assert!(folder_part.chars().all(|c| folder.contains(c)));
    }
}

#[test]
fn an_empty_folder_gives_the_bare_name() {
    for path in ["/mod.rs", r"\mod.rs"] {
        let line = panic_line(Some((path, 1)));
        assert_eq!(line.as_str(), "panic_at=mod.rs:1");
    }
}

#[test]
fn a_mod_file_line_allocates_nothing() {
    let path = "crates/framebind-core/src/app/mod.rs";
    let mut shown = 0;
    let ops = heap::ops_here(|| {
        let line = panic_line(Some((path, 42)));
        shown = line.as_str().len() + line.as_c_str().to_bytes().len();
    });
    assert_eq!(shown, 2 * "panic_at=app/mod.rs:42".len());
    assert_eq!(ops, 0);
}

#[test]
fn a_long_file_name_is_cut_to_the_buffer() {
    let name = "a".repeat(300);
    let line = panic_line(Some((&name, u32::MAX)));
    let text = line.as_str();
    assert_eq!(text.len(), MAX_LINE_BYTES);
    assert!(text.starts_with("panic_at=aaa"));
    assert!(
        text.ends_with(":4294967295"),
        "the line number is kept whole"
    );
}

#[test]
fn a_cut_never_splits_a_character() {
    // The room for a name is not a multiple of three, so a cut at the room's end falls inside a
    // three-byte character.
    let name = "€".repeat(100);
    let line = panic_line(Some((&name, 7)));
    let text = line.as_str();
    assert_ne!(text, UNKNOWN_LINE, "the bytes are valid text");
    let name_part = text
        .strip_prefix("panic_at=")
        .and_then(|rest| rest.strip_suffix(":7"))
        .expect("the prefix and the line number are kept");
    assert!(!name_part.is_empty() && name_part.chars().all(|c| c == '€'));
}

#[test]
fn the_line_ends_in_a_nul_for_logcat() {
    let line = panic_line(Some(("crates/framebind-text/src/edit.rs", 392)));
    assert_eq!(line.as_c_str().to_bytes(), b"panic_at=edit.rs:392");
}

#[test]
fn a_full_line_still_has_room_for_its_nul() {
    let name = "a".repeat(300);
    let line = panic_line(Some((&name, u32::MAX)));
    assert_eq!(line.as_str().len(), MAX_LINE_BYTES);
    assert_eq!(line.as_c_str().to_bytes(), line.as_str().as_bytes());
}

#[test]
fn a_write_past_the_text_room_is_refused() {
    use std::fmt::Write as _;
    let mut line = panic_line(None);
    let room = MAX_LINE_BYTES - line.as_str().len();
    // One byte too many would take the place of the NUL.
    assert!(line.write_str(&"x".repeat(room + 1)).is_err());
    assert_eq!(line.as_c_str().to_bytes(), b"panic_at=unknown");
    // Exactly the room left: the last byte of text, and the NUL still after it.
    assert!(line.write_str(&"x".repeat(room)).is_ok());
    assert_eq!(line.as_c_str().to_bytes().len(), MAX_LINE_BYTES);
}

#[test]
fn a_nul_in_the_name_gives_the_fixed_line() {
    let line = panic_line(Some(("src/a\0b.rs", 3)));
    assert_eq!(line.as_c_str(), c"panic_at=unknown");
}

#[test]
fn formatting_allocates_nothing() {
    let path = "crates/framebind-text/src/edit.rs";
    let mut shown = 0;
    let ops = heap::ops_here(|| {
        let line = panic_line(Some((path, 392)));
        shown = line.as_str().len() + line.as_c_str().to_bytes().len();
    });
    assert_eq!(shown, 2 * "panic_at=edit.rs:392".len());
    assert_eq!(ops, 0);
}

#[test]
fn no_location_prints_a_fixed_line() {
    assert_eq!(panic_line(None).as_str(), "panic_at=unknown");
}

#[test]
fn a_formatted_message_never_reaches_the_sink() {
    let mut line = 0;
    let lines = captured(|| {
        line = line!() + 1;
        panic!("{MARKER} is not in {}", 7);
    });
    assert_only_the_location(&lines, line);
}

#[test]
fn a_literal_message_never_reaches_the_sink() {
    let mut line = 0;
    let lines = captured(|| {
        line = line!() + 1;
        panic!("marker-secret-4f1a9c, written out");
    });
    assert_only_the_location(&lines, line);
}

#[test]
fn any_payload_type_never_reaches_the_sink() {
    let mut line = 0;
    let lines = captured(|| {
        line = line!() + 1;
        panic::panic_any(String::from(MARKER));
    });
    assert_only_the_location(&lines, line);
}

#[test]
fn a_string_slicing_panic_never_quotes_its_text() {
    // The standard library's own message for this panic quotes the character: "it is inside
    // 'é'". The hook never reads it.
    let text = format!("{MARKER}é");
    let inside = text.len() - 1;
    let mut line = 0;
    let lines = captured(|| {
        line = line!() + 1;
        let _ = &text[..inside];
    });
    assert_only_the_location(&lines, line);
}

#[test]
fn the_thread_name_never_reaches_the_sink() {
    let (lines, line) = std::thread::Builder::new()
        .name(MARKER.to_owned())
        .spawn(|| {
            let mut line = 0;
            let lines = captured(|| {
                line = line!() + 1;
                panic!("nothing secret here");
            });
            (lines, line)
        })
        .expect("the thread starts")
        .join()
        .expect("the panic was caught inside the thread");
    assert_only_the_location(&lines, line);
}

#[test]
fn the_first_installed_sink_wins() {
    let (first, second) = with_hook_swapped(|| {
        take(&FIRST);
        take(&SECOND);
        let once = Once::new();
        install_in(&once, first_sink);
        install_in(&once, second_sink);
        let _ = panic::catch_unwind(|| panic!("a message"));
        (take(&FIRST), take(&SECOND))
    });
    assert_eq!(first.len(), 1);
    assert!(second.is_empty(), "the second call changed nothing");
}

#[test]
fn a_panicking_body_still_restores_the_hook() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    with_hook_swapped(|| {
        panic::set_hook(Box::new(|_| {
            CALLS.fetch_add(1, Ordering::SeqCst);
        }));
        let _ = panic::catch_unwind(|| {
            with_hook_taken_out(|| {
                panic::set_hook(Box::new(|_| {}));
                panic!("the body fails");
            })
        });
        let _ = panic::catch_unwind(|| panic!("after the restore"));
    });
    assert_eq!(CALLS.load(Ordering::SeqCst), 1, "the first hook came back");
}
