//! What this crate's tests share: a C log callback that records into the calling thread, the
//! fixture font, a font entry builder, the counting allocator, the gallery in an app, the
//! elements an assistive technology reaches in a tree, and the accessibility glue's element port
//! and hook.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::rc::{Rc, Weak};
use std::sync::{Mutex, PoisonError};

use accesskit::NodeId;
use accesskit_consumer::Tree;
use framebind_core::{App, Capitalize, EnterAction, InputConfig, InputKind};
use framebind_host::testing::heap::Counting;
use framebind_text::{Font, FontCollection, TextPainter};

use crate::accessibility::{
    ElementPort, ElementRule, Hook, Layout, NestedControls, Posting, Shared, Target,
    element_children, label,
};
use crate::codes::{EDITOR_NO_SUGGESTIONS, EDITOR_NO_WRITING_TOOLS, EDITOR_SECURE};
use crate::fonts::{Collected, FontEntry};
use crate::log::{self, LogFn};

/// The tests count heap operations over the system allocator.
#[global_allocator]
static COUNTING: Counting<std::alloc::System> = Counting::new(std::alloc::System);

/// One frame at 60 Hz, in ns: the step the tests that run an `App` advance its clock by.
pub const FRAME_NS: i64 = 16_666_667;

const FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

thread_local! {
    /// The lines the calling thread's log callback got, as `(level, text)`.
    static LINES: RefCell<Vec<(i32, String)>> = const { RefCell::new(Vec::new()) };
}

/// A C log callback that records into the calling thread's list: parallel tests do not see each
/// other's lines, and a line logged on another thread (the render thread's) is not recorded here.
pub extern "C" fn record(level: i32, utf8: *const u8, len: usize) {
    // SAFETY: the callers in this crate pass the pointer and length of a live `&str`.
    let bytes = unsafe { std::slice::from_raw_parts(utf8, len) };
    let text = String::from_utf8_lossy(bytes).into_owned();
    LINES.with(|lines| lines.borrow_mut().push((level, text)));
}

/// The recording callback, as the exports take it.
pub fn recorder() -> Option<LogFn> {
    Some(record)
}

/// The lines recorded on this thread so far, and forgets them.
pub fn take_lines() -> Vec<(i32, String)> {
    LINES.with(|lines| std::mem::take(&mut *lines.borrow_mut()))
}

/// A one-font collection from a Latin and Japanese font in the repository.
pub fn fixture_fonts() -> FontCollection {
    FontCollection::single(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// [`fixture_fonts`] as `fonts::collection` hands it over: one face, none skipped.
pub fn fixture_collected() -> Collected {
    Collected {
        fonts: fixture_fonts(),
        faces: 1,
        skipped: 0,
        chain: 0,
        worker: true,
    }
}

/// The turn every test takes before it reads or writes the process-wide log callback.
static SINK_TURN: Mutex<()> = Mutex::new(());

/// Runs `body` in a process of its own: this test binary again, with `test` alone. For a test
/// that reads the process's memory footprint, which every test running beside it moves. `test` is
/// the calling test's path without the crate; a path that runs no test fails.
pub fn in_own_process(test: &str, body: impl FnOnce()) {
    const ALONE: &str = "FRAMEBIND_APPLE_TEST_ALONE";
    if std::env::var(ALONE).is_ok_and(|alone| alone == test) {
        return body();
    }
    let exe = std::env::current_exe().expect("the test binary's path");
    let output = std::process::Command::new(exe)
        .args(["--exact", test, "--test-threads=1"])
        .env(ALONE, test)
        .output()
        .expect("the test binary runs again");
    let out = String::from_utf8_lossy(&output.stdout);
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && out.contains("test result: ok. 1 passed"),
        "{test} alone, {}:\n{out}{err}",
        output.status
    );
}

/// The address of the process-wide log callback, read in its turn, so a test that changes the
/// callback does not move it under the read.
pub fn process_sink_address() -> Option<usize> {
    let _turn = SINK_TURN.lock().unwrap_or_else(PoisonError::into_inner);
    log::process_sink_now().map(|sink| sink as usize)
}

/// Runs `body` with `sink` as the process-wide log callback, and puts the callback that was there
/// back after. The callback is one global: tests that set it take turns.
pub fn with_process_sink<T>(sink: LogFn, body: impl FnOnce() -> T) -> T {
    let _turn = SINK_TURN.lock().unwrap_or_else(PoisonError::into_inner);
    // Puts the earlier sink back when the body returns or panics (a failing assert), so a
    // failing test leaves no sink behind for the next one.
    struct Restore(Option<LogFn>);
    impl Drop for Restore {
        fn drop(&mut self) {
            log::set_process_sink(self.0);
        }
    }
    let _restore = Restore(log::process_sink_now());
    log::set_process_sink(Some(sink));
    body()
}

/// A fresh folder under the system's temporary directory, removed on drop.
pub struct TempDir(pub std::path::PathBuf);

impl TempDir {
    pub fn new() -> TempDir {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("framebind-apple-fonts-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An entry that points at `path` and names no PostScript font.
pub fn entry(path: &[u8], kind: i32) -> FontEntry {
    FontEntry {
        path: path.as_ptr(),
        path_len: path.len(),
        postscript_name: std::ptr::null(),
        postscript_name_len: 0,
        kind,
    }
}

/// An entry that points at `path` and names the PostScript font `name`.
pub fn named_entry(path: &[u8], name: &[u8], kind: i32) -> FontEntry {
    FontEntry {
        postscript_name: name.as_ptr(),
        postscript_name_len: name.len(),
        ..entry(path, kind)
    }
}

/// The system font the tests map, and whether this Mac has it.
pub const SYSTEM_FONT: &str = "/System/Library/Fonts/SFNS.ttf";

/// Whether the system font file is on this machine; a test that needs it prints a fixed line and
/// returns when it is not.
pub fn system_font_present() -> bool {
    let present = std::path::Path::new(SYSTEM_FONT).exists();
    if !present {
        eprintln!("skipped: the system font file is absent");
    }
    present
}

/// A keyboard config of kind `kind` that asks for suggestions and no capitals.
pub fn input_config(kind: InputKind) -> InputConfig {
    InputConfig::new(kind, EnterAction::Default, true, Capitalize::None)
}

/// [`input_config`] of a secret, revealed or not.
pub fn secret_config(revealed: bool) -> InputConfig {
    input_config(InputKind::Secret { revealed })
}

/// The editor flags every secret has, masked or revealed.
pub const SECRET_FLAGS: u32 = EDITOR_SECURE | EDITOR_NO_SUGGESTIONS | EDITOR_NO_WRITING_TOOLS;

/// `text` as the UTF-16 units the shell hands over.
pub fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The gallery in an app at `scale`, 400 points wide and `height` high, after its first frame
/// and 90 more: on Home, at rest. Returns the app and the time of its last frame.
pub fn gallery_app(scale: f32, height: f32) -> (App, i64) {
    let painter = TextPainter::with_collection(fixture_fonts());
    let mut app = App::new(painter, framebind_gallery::gallery);
    app.set_viewport((400.0 * scale) as u32, (height * scale) as u32, scale);
    app.frame(0).expect("the first frame paints");
    let mut now_ns = 0;
    for _ in 0..90 {
        now_ns += FRAME_NS;
        app.frame(now_ns);
    }
    (app, now_ns)
}

/// Every element an assistive technology can reach from the root of `tree`, in reading order:
/// its id, its rule and its label. The root is the view, not an element.
pub(crate) fn reachable(tree: &Tree) -> Vec<(NodeId, ElementRule, Option<String>)> {
    let mut found = Vec::new();
    let mut stack = vec![tree.state().root()];
    while let Some(node) = stack.pop() {
        let rule = ElementRule::of(&node);
        if !node.is_root() && rule != ElementRule::Hidden {
            found.push((node.locate().0, rule, label(&node)));
        }
        stack.extend(
            element_children(&node)
                .collect::<Vec<_>>()
                .into_iter()
                .rev(),
        );
    }
    found
}

/// The first element of `tree` labelled `text` that an assistive technology can reach.
pub(crate) fn find_labelled(tree: &Tree, text: &str) -> Option<NodeId> {
    reachable(tree)
        .into_iter()
        .find(|(_, _, l)| l.as_deref() == Some(text))
        .map(|(id, _, _)| id)
}

/// [`find_labelled`], for an element the test needs: panics when none is reachable.
pub(crate) fn labelled(tree: &Tree, text: &str) -> NodeId {
    find_labelled(tree, text).unwrap_or_else(|| panic!("a reachable element labelled {text:?}"))
}

/// What [`FakePort`] and its elements did on this thread: counts and the last values only, so
/// recording allocates nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct FakeLog {
    pub installs: u32,
    /// `elements` calls.
    pub elements: u32,
    /// `element` calls.
    pub targets: u32,
    pub last_target: Option<Target>,
    pub forgets: u32,
    /// Updates posted.
    pub posts: usize,
    /// Posts made while a borrow of `Shared` was held.
    pub posts_under_borrow: u32,
    pub last_layout: Option<Layout>,
    /// Node ids the posted plans listed as gone.
    pub removed: usize,
    /// Elements dropped.
    pub drops: u32,
    /// Elements dropped while a borrow of `Shared` was held.
    pub drops_under_borrow: u32,
}

thread_local! {
    static FAKE: Cell<FakeLog> = const { Cell::new(FakeLog {
        installs: 0,
        elements: 0,
        targets: 0,
        last_target: None,
        forgets: 0,
        posts: 0,
        posts_under_borrow: 0,
        last_layout: None,
        removed: 0,
        drops: 0,
        drops_under_borrow: 0,
    }) };
    static HOOKED: RefCell<Weak<Shared<FakeElement>>> = const { RefCell::new(Weak::new()) };
    static HOOK_CALLS: Cell<u32> = const { Cell::new(0) };
    static HOOKS_UNDER_BORROW: Cell<u32> = const { Cell::new(0) };
    static OTHER_HOOK_CALLS: Cell<u32> = const { Cell::new(0) };
    static ON_POST: Cell<Option<fn()>> = const { Cell::new(None) };
}

/// What [`FakePort`] runs at each post on this thread, as UIKit may ask an element or the view
/// while a notification is posted; `None` for nothing. The export tests of the Mac host set it.
#[cfg(not(target_os = "ios"))]
pub fn on_post(act: Option<fn()>) {
    ON_POST.set(act);
}

fn note(change: impl FnOnce(&mut FakeLog)) {
    FAKE.with(|cell| {
        let mut log = cell.get();
        change(&mut log);
        cell.set(log);
    });
}

/// What the fake port did on this thread so far.
pub fn fake_log() -> FakeLog {
    FAKE.with(Cell::get)
}

/// The tests' element: it records its drop, and whether a borrow of `Shared` was held then.
pub struct FakeElement {
    shared: Weak<Shared<FakeElement>>,
}

impl Drop for FakeElement {
    fn drop(&mut self) {
        let under_borrow = self
            .shared
            .upgrade()
            .is_some_and(|shared| !shared.is_free());
        note(|log| {
            log.drops += 1;
            log.drops_under_borrow += u32::from(under_borrow);
        });
    }
}

/// The tests' element port: it makes an element for every node but the root when the view's
/// elements are asked for, and one for a hit, and records each call.
#[derive(Default)]
pub struct FakePort {
    shared: Weak<Shared<FakeElement>>,
}

impl FakePort {
    /// An element of `shared`, kept nowhere yet.
    pub fn element(shared: &Rc<Shared<FakeElement>>, _node: NodeId) -> FakeElement {
        FakeElement {
            shared: Rc::downgrade(shared),
        }
    }

    /// Keeps an element for `node` unless one is kept.
    fn make(shared: &Rc<Shared<FakeElement>>, node: NodeId) {
        if shared.read_elements(|map| map.contains_key(&node)) == Some(false) {
            shared.insert_element(node, FakePort::element(shared, node));
        }
    }
}

/// A non-null stand-in for an Objective-C object.
fn object(n: usize) -> *mut c_void {
    std::ptr::without_provenance_mut(n.max(1))
}

impl ElementPort for FakePort {
    type Element = FakeElement;

    const NESTED: NestedControls = NestedControls::Folded;

    const TELLS_VALUES: bool = false;

    /// As AppKit's, which the Mac host's tests stand in for.
    const TELLS_FOCUS_AFTER_DROP: bool = true;

    /// Any object is a view to the stand-in, which reads nothing through it.
    unsafe fn is_view(_address: NonNull<c_void>) -> bool {
        true
    }

    fn install(&mut self, shared: Weak<Shared<FakeElement>>) {
        note(|log| log.installs += 1);
        self.shared = shared;
    }

    fn elements(&mut self) -> *mut c_void {
        note(|log| log.elements += 1);
        let Some(shared) = self.shared.upgrade() else {
            return null_mut();
        };
        let ids = shared.read_tree(|tree| {
            let mut ids = Vec::new();
            let mut stack: Vec<_> = tree.state().root().children().collect();
            while let Some(node) = stack.pop() {
                ids.push(node.locate().0);
                stack.extend(node.children());
            }
            ids
        });
        for id in ids.unwrap_or_default() {
            FakePort::make(&shared, id);
        }
        object(shared.read_elements(|map| map.len()).unwrap_or(0))
    }

    fn element(&mut self, target: Target) -> *mut c_void {
        note(|log| {
            log.targets += 1;
            log.last_target = Some(target);
        });
        let (Some(shared), Target::Element(id)) = (self.shared.upgrade(), target) else {
            return object(1);
        };
        FakePort::make(&shared, id);
        object(2)
    }

    fn forget(&mut self) {
        note(|log| log.forgets += 1);
    }

    fn post(shared: &Rc<Shared<FakeElement>>, posting: &Posting) {
        let under_borrow = !shared.is_free();
        note(|log| {
            log.posts += 1;
            log.posts_under_borrow += u32::from(under_borrow);
            log.last_layout = Some(posting.layout());
            log.removed += posting.plan().removed().len();
        });
        if let Some(act) = ON_POST.get() {
            act();
        }
    }
}

/// [`FakePort`] with UIKit's answer to [`ElementPort::TELLS_FOCUS_AFTER_DROP`]: it passes every
/// call on to the fake.
#[derive(Default)]
pub struct QuietPort(FakePort);

impl ElementPort for QuietPort {
    type Element = FakeElement;

    const NESTED: NestedControls = FakePort::NESTED;

    const TELLS_VALUES: bool = FakePort::TELLS_VALUES;

    /// As UIKit's.
    const TELLS_FOCUS_AFTER_DROP: bool = false;

    /// As the fake's: any object is a view.
    unsafe fn is_view(_address: NonNull<c_void>) -> bool {
        true
    }

    fn install(&mut self, shared: Weak<Shared<FakeElement>>) {
        self.0.install(shared);
    }

    fn elements(&mut self) -> *mut c_void {
        self.0.elements()
    }

    fn element(&mut self, target: Target) -> *mut c_void {
        self.0.element(target)
    }

    fn forget(&mut self) {
        self.0.forget();
    }

    fn post(shared: &Rc<Shared<FakeElement>>, posting: &Posting) {
        FakePort::post(shared, posting);
    }
}

extern "C" fn count_hook(_context: *mut c_void) {
    HOOK_CALLS.with(|calls| calls.set(calls.get() + 1));
    let under_borrow = HOOKED.with(|hooked| {
        hooked
            .borrow()
            .upgrade()
            .is_some_and(|shared| !shared.is_free())
    });
    if under_borrow {
        HOOKS_UNDER_BORROW.with(|count| count.set(count.get() + 1));
    }
}

extern "C" fn count_other_hook(_context: *mut c_void) {
    OTHER_HOOK_CALLS.with(|calls| calls.set(calls.get() + 1));
}

/// A hook that counts its calls on this thread and notes a call made under a borrow of
/// `shared`.
pub fn test_hook(shared: &Rc<Shared<FakeElement>>) -> Hook {
    HOOKED.with(|hooked| *hooked.borrow_mut() = Rc::downgrade(shared));
    Hook::new(count_hook, null_mut())
}

/// A second hook, which a refused attach must not install.
pub fn other_hook() -> Hook {
    Hook::new(count_other_hook, null_mut())
}

/// The calls of [`test_hook`]'s hook on this thread. Panics when one ran under a borrow, or
/// when [`other_hook`]'s ran.
pub fn hook_calls() -> u32 {
    assert_eq!(
        HOOKS_UNDER_BORROW.with(Cell::get),
        0,
        "a hook ran under a Shared borrow"
    );
    assert_eq!(OTHER_HOOK_CALLS.with(Cell::get), 0, "the other hook ran");
    HOOK_CALLS.with(Cell::get)
}
