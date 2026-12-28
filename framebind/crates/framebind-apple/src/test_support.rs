//! What the unit tests share.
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

#[global_allocator]
static COUNTING: Counting<std::alloc::System> = Counting::new(std::alloc::System);

pub const FRAME_NS: i64 = 16_666_667;

const FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

thread_local! {
    static LINES: RefCell<Vec<(i32, String)>> = const { RefCell::new(Vec::new()) };
}

/// Records on the calling thread, so parallel tests do not see each other's lines. Lines of the
/// render thread are not recorded.
pub extern "C" fn record(level: i32, utf8: *const u8, len: usize) {
    // SAFETY: the callers in this crate pass the pointer and length of a live `&str`.
    let bytes = unsafe { std::slice::from_raw_parts(utf8, len) };
    let text = String::from_utf8_lossy(bytes).into_owned();
    LINES.with(|lines| lines.borrow_mut().push((level, text)));
}

pub fn recorder() -> Option<LogFn> {
    Some(record)
}

pub fn take_lines() -> Vec<(i32, String)> {
    LINES.with(|lines| std::mem::take(&mut *lines.borrow_mut()))
}

pub fn fixture_fonts() -> FontCollection {
    FontCollection::single(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

pub fn fixture_collected() -> Collected {
    Collected {
        fonts: fixture_fonts(),
        faces: 1,
        skipped: 0,
        chain: 0,
        worker: true,
    }
}

/// Taken by every test that reads or writes the process's log callback.
static SINK_TURN: Mutex<()> = Mutex::new(());

/// Runs `body` in a process of its own, this test binary with `test` alone, for a test that reads
/// the memory footprint. `test` is the calling test's path without the crate.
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

pub fn process_sink_address() -> Option<usize> {
    let _turn = SINK_TURN.lock().unwrap_or_else(PoisonError::into_inner);
    log::process_sink_now().map(|sink| sink as usize)
}

/// Runs `body` with `sink` as the process's log callback, then puts the old one back.
pub fn with_process_sink<T>(sink: LogFn, body: impl FnOnce() -> T) -> T {
    let _turn = SINK_TURN.lock().unwrap_or_else(PoisonError::into_inner);
    // Runs on a panic too, so a failing test leaves no sink behind.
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

pub fn entry(path: &[u8], kind: i32) -> FontEntry {
    FontEntry {
        path: path.as_ptr(),
        path_len: path.len(),
        postscript_name: std::ptr::null(),
        postscript_name_len: 0,
        kind,
    }
}

pub fn named_entry(path: &[u8], name: &[u8], kind: i32) -> FontEntry {
    FontEntry {
        postscript_name: name.as_ptr(),
        postscript_name_len: name.len(),
        ..entry(path, kind)
    }
}

pub const SYSTEM_FONT: &str = "/System/Library/Fonts/SFNS.ttf";

/// Prints a line when the system font is missing, for a test that then returns.
pub fn system_font_present() -> bool {
    let present = std::path::Path::new(SYSTEM_FONT).exists();
    if !present {
        eprintln!("skipped: the system font file is absent");
    }
    present
}

pub fn input_config(kind: InputKind) -> InputConfig {
    InputConfig::new(kind, EnterAction::Default, true, Capitalize::None)
}

pub fn secret_config(revealed: bool) -> InputConfig {
    input_config(InputKind::Secret { revealed })
}

pub const SECRET_FLAGS: u32 = EDITOR_SECURE | EDITOR_NO_SUGGESTIONS | EDITOR_NO_WRITING_TOOLS;

pub fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The gallery at rest on Home, 400 points wide, and the time of its last frame.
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

/// Every element that can be reached from the root, in reading order. The root is the view.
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

pub(crate) fn find_labelled(tree: &Tree, text: &str) -> Option<NodeId> {
    reachable(tree)
        .into_iter()
        .find(|(_, _, l)| l.as_deref() == Some(text))
        .map(|(id, _, _)| id)
}

pub(crate) fn labelled(tree: &Tree, text: &str) -> NodeId {
    find_labelled(tree, text).unwrap_or_else(|| panic!("a reachable element labelled {text:?}"))
}

/// What [`FakePort`] did on this thread. Recording allocates nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct FakeLog {
    pub installs: u32,
    pub elements: u32,
    pub targets: u32,
    pub last_target: Option<Target>,
    pub forgets: u32,
    pub posts: usize,
    pub posts_under_borrow: u32,
    pub last_layout: Option<Layout>,
    pub removed: usize,
    pub drops: u32,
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

/// Sets what [`FakePort`] runs at each post, since the system may ask an element from inside one.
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

pub fn fake_log() -> FakeLog {
    FAKE.with(Cell::get)
}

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

/// Makes an element for every node when the view's elements are asked for, and one for a hit.
#[derive(Default)]
pub struct FakePort {
    shared: Weak<Shared<FakeElement>>,
}

impl FakePort {
    pub fn element(shared: &Rc<Shared<FakeElement>>, _node: NodeId) -> FakeElement {
        FakeElement {
            shared: Rc::downgrade(shared),
        }
    }

    fn make(shared: &Rc<Shared<FakeElement>>, node: NodeId) {
        if shared.read_elements(|map| map.contains_key(&node)) == Some(false) {
            shared.insert_element(node, FakePort::element(shared, node));
        }
    }
}

fn object(n: usize) -> *mut c_void {
    std::ptr::without_provenance_mut(n.max(1))
}

impl ElementPort for FakePort {
    type Element = FakeElement;

    const NESTED: NestedControls = NestedControls::Folded;

    const TELLS_VALUES: bool = false;

    /// As AppKit's.
    const TELLS_FOCUS_AFTER_DROP: bool = true;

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

/// [`FakePort`] with UIKit's [`ElementPort::TELLS_FOCUS_AFTER_DROP`].
#[derive(Default)]
pub struct QuietPort(FakePort);

impl ElementPort for QuietPort {
    type Element = FakeElement;

    const NESTED: NestedControls = FakePort::NESTED;

    const TELLS_VALUES: bool = FakePort::TELLS_VALUES;

    const TELLS_FOCUS_AFTER_DROP: bool = false;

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

/// Counts its calls on this thread and notes a call made under a borrow of `shared`.
pub fn test_hook(shared: &Rc<Shared<FakeElement>>) -> Hook {
    HOOKED.with(|hooked| *hooked.borrow_mut() = Rc::downgrade(shared));
    Hook::new(count_hook, null_mut())
}

/// The hook of a refused attach.
pub fn other_hook() -> Hook {
    Hook::new(count_other_hook, null_mut())
}

/// The calls of [`test_hook`]'s hook. Panics when one ran under a borrow or [`other_hook`]'s ran.
pub fn hook_calls() -> u32 {
    assert_eq!(
        HOOKS_UNDER_BORROW.with(Cell::get),
        0,
        "a hook ran under a Shared borrow"
    );
    assert_eq!(OTHER_HOOK_CALLS.with(Cell::get), 0, "the other hook ran");
    HOOK_CALLS.with(Cell::get)
}
