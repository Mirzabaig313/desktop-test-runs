//! The native Mac's picker, `NSOpenPanel`, declared by hand.

use std::cell::Cell;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObject};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, class, extern_class, msg_send};
use objc2_foundation::{NSArray, NSURL};

use super::content_type::{UTType, offered};
use super::{ShownAnswer, after, guarded};
use crate::outcome::PickAnswer;
use crate::presenter::{Place, Stage};

extern_class!(
    /// A subclass of `NSSavePanel`, a panel and so a window: main thread only.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    pub(super) struct NSOpenPanel;
);

// Nothing is called by symbol. The line loads the classes in a program with no window of its own
// yet.
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

type ModalResponse = isize;
/// `NSModalResponseOK`.
const RESPONSE_OK: ModalResponse = 1;
/// `NSModalResponseCancel`.
const RESPONSE_CANCEL: ModalResponse = 0;

impl NSOpenPanel {
    /// With no `types` the panel offers every file.
    fn for_one_file(
        _mtm: MainThreadMarker,
        types: &NSArray<UTType>,
    ) -> Option<Retained<NSOpenPanel>> {
        // SAFETY: on the main thread, as the marker shows. `+openPanel` takes nothing and returns a
        // panel. A nil is taken as none.
        let panel: Option<Retained<NSOpenPanel>> =
            unsafe { msg_send![NSOpenPanel::class(), openPanel] };
        let panel = panel?;
        // SAFETY: setters of `NSSavePanel` and `NSOpenPanel`, each with its property's type. The
        // types go first: from macOS 27 they change the other two.
        unsafe {
            let _: () = msg_send![&panel, setAllowedContentTypes: types];
            let _: () = msg_send![&panel, setCanChooseFiles: true];
            let _: () = msg_send![&panel, setCanChooseDirectories: false];
            let _: () = msg_send![&panel, setAllowsMultipleSelection: false];
        }
        Some(panel)
    }

    fn is_visible(&self) -> bool {
        // SAFETY: a getter of `NSWindow`, on the main thread, where the panel lives.
        unsafe { msg_send![self, isVisible] }
    }

    fn order_out(&self) {
        let sender: Option<&AnyObject> = None;
        // SAFETY: a method of `NSWindow` that takes a nullable sender, on the main thread.
        unsafe { msg_send![self, orderOut: sender] }
    }

    fn urls(&self) -> Retained<NSArray<NSURL>> {
        // SAFETY: a getter of `NSOpenPanel`, on the main thread, where the panel lives.
        unsafe { msg_send![self, URLs] }
    }
}

#[derive(Clone, Copy)]
pub(super) struct SystemStage;

impl Stage for SystemStage {
    type Picker = Retained<NSOpenPanel>;
    type Weak = Weak<NSOpenPanel>;

    /// Always free: a sheet waits its turn when its window has another one (`AppKit/NSWindow.h`).
    fn place(&self) -> Place {
        MainThreadMarker::new().map_or(Place::None, |_| Place::Free)
    }

    fn make(&self, types: &[String]) -> Option<Retained<NSOpenPanel>> {
        let types = NSArray::from_retained_slice(&offered(types));
        NSOpenPanel::for_one_file(MainThreadMarker::new()?, &types)
    }

    /// Shows the panel as a sheet on the window in use, or as a window of its own when there is
    /// none. Never as a modal loop, which would hold the main thread.
    fn show(&self, panel: &Retained<NSOpenPanel>, pick: u64, answer: PickAnswer) {
        let answer = ShownAnswer { pick, answer };
        // The handler holds the panel until it is called, as the headers do not say that AppKit
        // does.
        let shown = Cell::new(Some(panel.clone()));
        let handler = RcBlock::new(move |response: ModalResponse| {
            guarded(|| {
                let panel = shown.take();
                end(&answer, response, panel.as_deref());
                // Released by the run loop's pool, after AppKit's own code of this panel returned.
                let _ = panel.map(Retained::autorelease_ptr);
            });
        });
        match window_in_use(panel.mtm()) {
            // SAFETY: the method takes a window and a block that takes the response
            // (`NSSavePanel.h`). The panel copies the block and calls it on the main thread once
            // the user closed it.
            Some(window) => unsafe {
                msg_send![panel, beginSheetModalForWindow: &*window, completionHandler: &*handler]
            },
            // SAFETY: as above, without the window.
            None => unsafe { msg_send![panel, beginWithCompletionHandler: &*handler] },
        }
    }

    /// A panel that cannot be shown calls its handler instead (`NSSavePanel.h`).
    fn is_refused(&self, _panel: &Retained<NSOpenPanel>) -> bool {
        false
    }

    fn settle(&self, _panel: &Retained<NSOpenPanel>) {}

    fn is_opening(&self, _panel: &Retained<NSOpenPanel>) -> bool {
        false
    }

    fn is_gone(&self, panel: &Retained<NSOpenPanel>) -> bool {
        !panel.is_visible() && sheet_parent(panel).is_none()
    }

    /// Does what the panel's Cancel button does. Its completion handler follows.
    fn close(&self, panel: &Retained<NSOpenPanel>) {
        let sender: Option<&AnyObject> = None;
        // SAFETY: an action of `NSSavePanel` that takes a nullable sender, on the main thread,
        // where the panel lives.
        unsafe { msg_send![panel, cancel: sender] }
    }

    fn weak(panel: &Retained<NSOpenPanel>) -> Weak<NSOpenPanel> {
        Weak::from_retained(panel)
    }

    fn load(weak: &Weak<NSOpenPanel>) -> Option<Retained<NSOpenPanel>> {
        weak.load()
    }

    fn later(&self, millis: u32, work: Box<dyn FnOnce()>) {
        if let Some(mtm) = MainThreadMarker::new() {
            after(mtm, millis, work);
        }
    }
}

pub(super) fn end(answer: &ShownAnswer, response: ModalResponse, panel: Option<&NSOpenPanel>) {
    let urls = panel
        .filter(|_| response == RESPONSE_OK)
        .map(NSOpenPanel::urls);
    if let Some(panel) = panel {
        // The sheet may still be on the screen, and the app may show something as soon as it has
        // the answer.
        panel.order_out();
    }
    match (response, urls) {
        (RESPONSE_OK, Some(urls)) => answer.picked(&urls),
        (RESPONSE_CANCEL, _) => answer.closed(),
        // `NSModalResponseAbort`: the panel could not be shown.
        _ => answer.failed(),
    }
}

/// The app's key window, else its main one. For a sheet, the window it is on.
fn window_in_use(_mtm: MainThreadMarker) -> Option<Retained<AnyObject>> {
    // SAFETY: on the main thread, as the marker shows. These are the class property
    // `sharedApplication` and two nullable window properties of `NSApplication`.
    let window = unsafe {
        let app: Option<Retained<AnyObject>> = msg_send![class!(NSApplication), sharedApplication];
        let app = app?;
        let key: Option<Retained<AnyObject>> = msg_send![&app, keyWindow];
        key.or_else(|| msg_send![&app, mainWindow])
    };
    let mut window = window?;
    while let Some(parent) = sheet_parent(&window) {
        window = parent;
    }
    Some(window)
}

/// The window that `window` is a sheet of, until it is off the screen.
fn sheet_parent(window: &AnyObject) -> Option<Retained<AnyObject>> {
    // SAFETY: a getter of `NSWindow`, sent to a window, on the main thread, where every window
    // lives.
    unsafe { msg_send![window, sheetParent] }
}
