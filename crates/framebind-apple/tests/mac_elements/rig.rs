//! A host with its window, view and layer, the exports, and an element asked as AppKit asks it.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;

use framebind_apple::codes::{DENSITY_COMPACT, FONT_PRIMARY};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{MainThreadMarker, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSNumber, NSString};
use objc2_quartz_core::CAMetalLayer;

use crate::notices;

/// The system font, in a folder the host maps fonts from.
pub const SYSTEM_FONT: &str = "/System/Library/Fonts/SFNS.ttf";

/// One 60 Hz frame, in ns.
const FRAME_NS: i64 = 16_666_667;

/// Where the window's content starts on the screen, away from its corner.
const ORIGIN: CGPoint = CGPoint::new(230.0, 170.0);

/// `FramebindFontEntry`, as `framebind_host.h` declares it.
#[repr(C)]
struct FontEntry {
    path: *const u8,
    path_len: usize,
    postscript_name: *const u8,
    postscript_name_len: usize,
    kind: i32,
}

type LogFn = extern "C" fn(level: i32, utf8: *const u8, len: usize);
type HookFn = extern "C" fn(context: *mut c_void);

// SAFETY: each declaration is copied from `framebind_host.h`, with the Rust types the crate's
// exports take; the definitions are the `#[unsafe(no_mangle)]` exports of `framebind-apple`, linked
// into this binary. The `safe` ones take plain values only, and each runs in its export's guard,
// which refuses a handle that names no host on this thread.
unsafe extern "C" {
    fn framebind_host_create(
        fonts: *const FontEntry,
        n: usize,
        locale: *const u8,
        locale_len: usize,
        log: Option<LogFn>,
    ) -> i64;
    safe fn framebind_host_destroy(host: i64);
    fn framebind_host_attach_layer(host: i64, layer: *mut c_void, w: u32, h: u32) -> bool;
    safe fn framebind_host_set_density(host: i64, density: i32) -> bool;
    safe fn framebind_host_config(
        host: i64,
        scale: f32,
        font: f32,
        weight: i32,
        dark: bool,
    ) -> bool;
    safe fn framebind_host_frame(host: i64, now_ns: i64) -> bool;
    safe fn framebind_host_foreground(host: i64, foreground: bool);
    fn framebind_host_ime_edit(
        host: i64,
        op: i32,
        units: *const u16,
        len: usize,
        a: i64,
        b: i64,
    ) -> bool;
    fn framebind_host_accessibility_attach(
        host: i64,
        view: *mut c_void,
        hook: Option<HookFn>,
        context: *mut c_void,
    ) -> bool;
    safe fn framebind_host_accessibility_appear(host: i64, running: bool);
    safe fn framebind_host_accessibility_elements(host: i64) -> *mut c_void;
    safe fn framebind_host_accessibility_hit_test(host: i64, x_pt: f64, y_pt: f64) -> *mut c_void;
    safe fn framebind_host_accessibility_focused(host: i64) -> *mut c_void;
    safe fn framebind_host_accessibility_flush(host: i64) -> bool;
    safe fn framebind_host_accessibility_report(host: i64, assistive: bool);
}

thread_local! {
    static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static HOOKS: Cell<u32> = const { Cell::new(0) };
    /// The host of the running check, for what runs inside a notification.
    static HOST: Cell<i64> = const { Cell::new(0) };
    static ANSWERED: Cell<u32> = const { Cell::new(0) };
}

extern "C" fn record(_level: i32, utf8: *const u8, len: usize) {
    // SAFETY: the host passes the pointer and the length of a live string.
    let bytes = unsafe { std::slice::from_raw_parts(utf8, len) };
    LINES.with_borrow_mut(|lines| lines.push(String::from_utf8_lossy(bytes).into_owned()));
}

extern "C" fn hook(_context: *mut c_void) {
    HOOKS.set(HOOKS.get() + 1);
}

/// The lines the host logged so far, and forgets them.
pub fn take_lines() -> Vec<String> {
    LINES.take()
}

/// The hook's calls so far, and forgets them.
pub fn take_hooks() -> u32 {
    HOOKS.replace(0)
}

/// Asks the view for its elements from inside a notification, and counts an answer.
pub fn ask_inside() {
    let answer = framebind_host_accessibility_elements(HOST.get());
    ANSWERED.set(ANSWERED.get() + u32::from(!answer.is_null()));
}

/// The answers [`ask_inside`] got.
pub fn take_answered() -> u32 {
    ANSWERED.replace(0)
}

/// Whether this machine has a Metal device: `CAMetalLayer`'s preferred one.
pub fn has_metal() -> bool {
    let layer = CAMetalLayer::new();
    // SAFETY: `CAMetalLayer.h`: `@property (nullable, readonly) id<MTLDevice> preferredDevice`.
    let device: Option<Retained<AnyObject>> = unsafe { msg_send![&*layer, preferredDevice] };
    device.is_some()
}

/// The object of `class` that `init` gives.
pub fn made(class: &std::ffi::CStr) -> Retained<AnyObject> {
    let class = AnyClass::get(class).expect("AppKit is linked");
    // SAFETY: `new` of an AppKit or Foundation class on the main thread.
    unsafe { msg_send![class, new] }
}

/// A borderless window that is never shown, with a plain `NSView` of `width` by `height` points as
/// its content.
fn window_with_view(width: f64, height: f64) -> (Retained<AnyObject>, Retained<AnyObject>) {
    let application = AnyClass::get(c"NSApplication").expect("AppKit is linked");
    let window = AnyClass::get(c"NSWindow").expect("AppKit is linked");
    let content = CGRect::new(ORIGIN, CGSize::new(width, height));
    let view = made(c"NSView");
    // SAFETY: `sharedApplication`, `NSWindow`'s designated initialiser with a borderless style (0)
    // and a buffered backing (2), and `setContentView:`, each with the types of AppKit's headers,
    // on the main thread. The window is retained here, so closing it must not release it.
    unsafe {
        let _: Retained<AnyObject> = msg_send![application, sharedApplication];
        let window: objc2::rc::Allocated<AnyObject> = msg_send![window, alloc];
        let window: Retained<AnyObject> = msg_send![
            window,
            initWithContentRect: content,
            styleMask: 0_usize,
            backing: 2_usize,
            defer: true
        ];
        let _: () = msg_send![&*window, setReleasedWhenClosed: false];
        let _: () = msg_send![&*window, setContentView: &*view];
        (window, view)
    }
}

/// A started gallery: the host, what it hangs under, and its clock.
pub struct Rig {
    pub host: i64,
    pub view: Retained<AnyObject>,
    pub window: Retained<AnyObject>,
    size: CGSize,
    now_ns: i64,
    _layer: Retained<CAMetalLayer>,
}

impl Rig {
    /// The gallery at rest on Home in a window of 1,000 by 900 points at scale 2, attached and not
    /// asked.
    pub fn new() -> Rig {
        Rig::sized(1000.0, 900.0, 2.0)
    }

    /// [`Rig::new`] at another size and scale.
    pub fn sized(width: f64, height: f64, scale: f32) -> Rig {
        let mut rig = Rig::unattached(width, height, scale);
        assert!(rig.attach(&rig.view), "the first attach");
        rig.settle();
        rig
    }

    /// A host whose elements hang under nothing.
    pub fn bare() -> Rig {
        Rig::unattached(400.0, 300.0, 2.0)
    }

    fn unattached(width: f64, height: f64, scale: f32) -> Rig {
        MainThreadMarker::new().expect("the checks run on the main thread");
        take_lines();
        take_hooks();
        notices::take();
        let font = FontEntry {
            path: SYSTEM_FONT.as_ptr(),
            path_len: SYSTEM_FONT.len(),
            postscript_name: std::ptr::null(),
            postscript_name_len: 0,
            kind: FONT_PRIMARY,
        };
        let locale = "en";
        // SAFETY: `font`, its path and `locale` are live for the call; `record` may be called from
        // any thread for the rest of the process; this is the main thread.
        let host =
            unsafe { framebind_host_create(&font, 1, locale.as_ptr(), locale.len(), Some(record)) };
        assert_ne!(host, 0, "the host starts");
        // The host's own panic hook logs no message: a failed check says which line it is.
        std::panic::set_hook(Box::new(|info| eprintln!("{info}")));
        HOST.set(host);
        framebind_host_set_density(host, DENSITY_COMPACT);
        // False for the scale a host starts with.
        framebind_host_config(host, scale, 1.0, 0, false);
        let layer = CAMetalLayer::new();
        let pointer = Retained::as_ptr(&layer).cast_mut().cast();
        let px = |points: f64| (points * f64::from(scale)) as u32;
        // SAFETY: a live `CAMetalLayer`, which the rig keeps past the host's destroy.
        assert!(unsafe { framebind_host_attach_layer(host, pointer, px(width), px(height)) });
        let (window, view) = window_with_view(width, height);
        Rig {
            host,
            view,
            window,
            size: CGSize::new(width, height),
            now_ns: 0,
            _layer: layer,
        }
    }

    /// [`Rig::new`], asked once.
    pub fn asked() -> Rig {
        let rig = Rig::new();
        assert!(!rig.elements().is_empty());
        rig
    }

    /// The attach export with `object` as the view.
    pub fn attach(&self, object: &Retained<AnyObject>) -> bool {
        let address = Retained::as_ptr(object).cast_mut().cast();
        // SAFETY: a live object, which each check keeps past the host; the hook reads nothing.
        unsafe {
            framebind_host_accessibility_attach(
                self.host,
                address,
                Some(hook),
                std::ptr::null_mut(),
            )
        }
    }

    /// One frame with the flush of the shell's after-call step; whether another is wanted.
    pub fn frame(&mut self) -> bool {
        self.now_ns += FRAME_NS;
        let wanted = framebind_host_frame(self.host, self.now_ns);
        self.flush() || wanted
    }

    /// Frames until none was wanted for longer than a routine change waits. A focused field's
    /// caret keeps a deadline, so "no deadline" is no end.
    pub fn settle(&mut self) {
        const STILL_FRAMES: u32 = 12;
        let mut still = 0;
        for _ in 0..900 {
            still = if self.frame() { 0 } else { still + 1 };
            if still == STILL_FRAMES {
                return;
            }
        }
        panic!("the app settles within 900 frames");
    }

    /// The shared application object.
    pub fn application(&self) -> Retained<AnyObject> {
        let application = AnyClass::get(c"NSApplication").expect("AppKit is linked");
        // SAFETY: `sharedApplication`, with the types of `NSApplication.h`, on the main thread.
        unsafe { msg_send![application, sharedApplication] }
    }

    pub fn flush(&self) -> bool {
        framebind_host_accessibility_flush(self.host)
    }

    pub fn appear(&self, running: bool) {
        framebind_host_accessibility_appear(self.host, running);
    }

    pub fn foreground(&self, shown: bool) {
        framebind_host_foreground(self.host, shown);
    }

    /// The trees built so far, from the report's line.
    pub fn trees(&self) -> String {
        take_lines();
        framebind_host_accessibility_report(self.host, false);
        take_lines().pop().expect("a line")
    }

    /// Types `text` into the focused field.
    pub fn type_text(&mut self, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        let op = framebind_apple::codes::EDIT_COMMIT;
        // SAFETY: `units` is live for the call, with its length.
        unsafe { framebind_host_ime_edit(self.host, op, units.as_ptr(), units.len(), 1, 0) };
        self.settle();
    }

    /// The view's elements, as the shell's `accessibilityChildren` hands them on; none for null.
    pub fn elements(&self) -> Vec<Element> {
        let array: *mut NSArray<AnyObject> =
            framebind_host_accessibility_elements(self.host).cast();
        // SAFETY: null or an autoreleased array of objects, inside the check's pool.
        let array = unsafe { Retained::retain(array) };
        array.map_or_else(Vec::new, |array| array.iter().map(Element).collect())
    }

    pub fn hit(&self, x_pt: f64, y_pt: f64) -> Option<Element> {
        object_at(framebind_host_accessibility_hit_test(self.host, x_pt, y_pt)).map(Element)
    }

    pub fn focused(&self) -> Option<Element> {
        object_at(framebind_host_accessibility_focused(self.host)).map(Element)
    }

    /// Every element, depth first, each with its depth.
    pub fn walk(&self) -> Vec<(usize, Element)> {
        let mut found = Vec::new();
        let mut waiting: Vec<_> = self.elements().into_iter().rev().map(|e| (0, e)).collect();
        while let Some((depth, element)) = waiting.pop() {
            waiting.extend(element.children().into_iter().rev().map(|e| (depth + 1, e)));
            found.push((depth, element));
        }
        found
    }

    /// The first element of `role` that says `name`, as its label or as a text's value.
    pub fn find(&self, role: &str, name: &str) -> Option<Element> {
        self.walk()
            .into_iter()
            .map(|(_, element)| element)
            .find(|e| e.role() == role && e.says().as_deref() == Some(name))
    }

    /// [`Rig::find`], for an element the check needs.
    pub fn the(&self, role: &str, name: &str) -> Element {
        self.find(role, name)
            .unwrap_or_else(|| panic!("no {role} {name:?} among {:#?}", self.names()))
    }

    /// Every element as `depth role name`.
    pub fn names(&self) -> Vec<String> {
        self.walk()
            .iter()
            .map(|(depth, e)| format!("{depth} {} {:?}", e.role(), e.says()))
            .collect()
    }

    /// Presses the element and settles.
    pub fn press(&mut self, role: &str, name: &str) {
        assert!(self.the(role, name).press(), "{name:?} takes a press");
        self.settle();
    }

    /// Opens the page of the sidebar's row `title`.
    pub fn open(&mut self, title: &str) {
        let row = self
            .walk()
            .into_iter()
            .map(|(_, e)| e)
            .find(|e| {
                e.allows_press()
                    && e.label()
                        .is_some_and(|l| l == title || l.starts_with(&format!("{title}, ")))
            })
            .unwrap_or_else(|| panic!("no row {title:?} among {:#?}", self.names()));
        assert!(row.press());
        self.settle();
    }

    /// A rectangle of the screen as `[x, y, width, height]` in the view's points from its top left.
    pub fn in_view(&self, frame: CGRect) -> [f64; 4] {
        let top = ORIGIN.y + self.size.height;
        [
            frame.origin.x - ORIGIN.x,
            top - frame.origin.y - frame.size.height,
            frame.size.width,
            frame.size.height,
        ]
    }

    pub fn destroy(&self) {
        framebind_host_destroy(self.host);
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        notices::on_notice(None);
        framebind_host_destroy(self.host);
    }
}

/// The object at `address`, retained; `None` for null.
fn object_at(address: *mut c_void) -> Option<Retained<AnyObject>> {
    let object = NonNull::new(address)?.cast::<AnyObject>();
    // SAFETY: the exports answer null or a live object at +0, inside the check's pool.
    unsafe { Retained::retain(object.as_ptr()) }
}

/// An element, or any object AppKit could hold, asked by messages.
#[derive(Clone, Debug)]
pub struct Element(pub Retained<AnyObject>);

/// The same object.
impl PartialEq for Element {
    fn eq(&self, other: &Element) -> bool {
        Retained::as_ptr(&self.0) == Retained::as_ptr(&other.0)
    }
}

macro_rules! asks {
    ($($name:ident: $selector:ident -> $answer:ty),* $(,)?) => {
        $(
            pub fn $name(&self) -> $answer {
                // SAFETY: an `NSAccessibility` getter with the result type its header declares.
                unsafe { msg_send![&*self.0, $selector] }
            }
        )*
    };
}

impl Element {
    asks! {
        raw_role: accessibilityRole -> Option<Retained<NSString>>,
        raw_subrole: accessibilitySubrole -> Option<Retained<NSString>>,
        raw_role_description: accessibilityRoleDescription -> Option<Retained<NSString>>,
        raw_label: accessibilityLabel -> Option<Retained<NSString>>,
        raw_help: accessibilityHelp -> Option<Retained<NSString>>,
        raw_value_description: accessibilityValueDescription -> Option<Retained<NSString>>,
        raw_title: accessibilityTitle -> Option<Retained<NSString>>,
        raw_placeholder: accessibilityPlaceholderValue -> Option<Retained<NSString>>,
        raw_identifier: accessibilityIdentifier -> Option<Retained<NSString>>,
        raw_selected_text: accessibilitySelectedText -> Option<Retained<NSString>>,
        raw_value: accessibilityValue -> Option<Retained<AnyObject>>,
        raw_min: accessibilityMinValue -> Option<Retained<AnyObject>>,
        raw_max: accessibilityMaxValue -> Option<Retained<AnyObject>>,
        raw_parent: accessibilityParent -> Option<Retained<AnyObject>>,
        raw_window: accessibilityWindow -> Option<Retained<AnyObject>>,
        raw_top_level: accessibilityTopLevelUIElement -> Option<Retained<AnyObject>>,
        raw_children: accessibilityChildren -> Option<Retained<NSArray<AnyObject>>>,
        raw_actions: accessibilityCustomActions -> Option<Retained<NSArray<AnyObject>>>,
        raw_names: accessibilityActionNames -> Retained<NSArray<NSString>>,
        frame: accessibilityFrame -> CGRect,
        characters: accessibilityNumberOfCharacters -> isize,
        is_element: isAccessibilityElement -> bool,
        is_enabled: isAccessibilityEnabled -> bool,
        is_selected: isAccessibilitySelected -> bool,
        is_modal: isAccessibilityModal -> bool,
        is_focused: isAccessibilityFocused -> bool,
        press: accessibilityPerformPress -> bool,
        increment: accessibilityPerformIncrement -> bool,
        decrement: accessibilityPerformDecrement -> bool,
        notifies_when_destroyed: accessibilityNotifiesWhenDestroyed -> bool,
    }

    pub fn role(&self) -> String {
        self.raw_role().map_or_else(String::new, |s| s.to_string())
    }

    pub fn subrole(&self) -> Option<String> {
        self.raw_subrole().map(|s| s.to_string())
    }

    pub fn label(&self) -> Option<String> {
        self.raw_label().map(|s| s.to_string())
    }

    /// The value, when it is a text.
    pub fn text(&self) -> Option<String> {
        self.raw_value()?
            .downcast_ref::<NSString>()
            .map(ToString::to_string)
    }

    /// The value, when it is a number.
    pub fn number(&self) -> Option<f64> {
        number(self.raw_value())
    }

    pub fn parent(&self) -> Option<Element> {
        self.raw_parent().map(Element)
    }

    pub fn window(&self) -> Option<Element> {
        self.raw_window().map(Element)
    }

    pub fn top_level(&self) -> Option<Element> {
        self.raw_top_level().map(Element)
    }

    /// What names the element: its label, or a text's words.
    pub fn says(&self) -> Option<String> {
        self.label().or_else(|| self.text())
    }

    pub fn children(&self) -> Vec<Element> {
        self.raw_children()
            .map_or_else(Vec::new, |array| array.iter().map(Element).collect())
    }

    pub fn page_scrolls(&self) -> Vec<String> {
        self.raw_names().iter().map(|n| n.to_string()).collect()
    }

    pub fn perform(&self, action: &str) {
        let action = NSString::from_str(action);
        // SAFETY: `NSAccessibility.h`: `- (void)accessibilityPerformAction:(NSString *)action`.
        unsafe { msg_send![&*self.0, accessibilityPerformAction: &*action] }
    }

    pub fn focus(&self, focused: bool) {
        // SAFETY: the setter of `accessibilityFocused`, which takes a `BOOL`.
        unsafe { msg_send![&*self.0, setAccessibilityFocused: focused] }
    }

    /// Writes a value, as a program with the Accessibility permission can ask.
    pub fn write(&self, text: &str) {
        let text = NSString::from_str(text);
        // SAFETY: the setter of `accessibilityValue`, which takes an object.
        unsafe { msg_send![&*self.0, setAccessibilityValue: &*text] }
    }

    pub fn allows(&self, selector: Sel) -> bool {
        // SAFETY: `- (BOOL)isAccessibilitySelectorAllowed:(SEL)selector`.
        unsafe { msg_send![&*self.0, isAccessibilitySelectorAllowed: selector] }
    }

    pub fn allows_press(&self) -> bool {
        self.allows(objc2::sel!(accessibilityPerformPress))
    }

    /// The custom actions' names.
    pub fn actions(&self) -> Vec<String> {
        self.raw_actions().map_or_else(Vec::new, |actions| {
            actions
                .iter()
                .map(|action| {
                    // SAFETY: `NSAccessibilityCustomAction.h`: `@property (copy) NSString *name`.
                    let name: Retained<NSString> = unsafe { msg_send![&*action, name] };
                    name.to_string()
                })
                .collect()
        })
    }

    /// Performs `action` as AppKit does: its selector on its target, with the action.
    pub fn perform_custom(&self, action: &AnyObject) -> bool {
        // SAFETY: the selector every custom action of an element has, in the second form
        // `NSAccessibilityCustomAction.h` allows: the action in, a `BOOL` out.
        unsafe { msg_send![&*self.0, performCustomAction: action] }
    }
}

/// `object` as a number.
pub fn number(object: Option<Retained<AnyObject>>) -> Option<f64> {
    object?.downcast_ref::<NSNumber>().map(NSNumber::as_f64)
}
