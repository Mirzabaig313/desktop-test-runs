//! The app's open dialogs, for warnings about misplaced overlays and for the controls beside a
//! dialog.
//!
//! There is no overlay layer above the whole window, so three cases go wrong and are logged. A
//! dialog inside a scroll view disappears with its content. A snackbar shown over a dialog cannot
//! be reached. A dialog built before the one that opens it loses the focus when it closes.
//!
//! The state is kept per app, so two apps on one thread do not see each other's dialogs.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use framebind_core::{BuildCx, ElementId, after, app_local, warn};

#[derive(Default)]
struct OverlayChecks {
    scroll_builds: Cell<u32>,
    /// Every dialog that has not been dropped.
    dialogs: RefCell<Vec<Weak<DialogState>>>,
}

pub(crate) struct DialogState {
    /// Set while the dialog's overlay shows.
    pub(crate) shown: Cell<bool>,
    /// Ends a running exit at once.
    pub(crate) end_exit: Box<dyn Fn()>,
}

/// Lowers the count when it drops, also when a build panics. It holds the checks itself, because a
/// drop may run outside the runtime.
struct ScrollBuild(Rc<OverlayChecks>);

impl Drop for ScrollBuild {
    fn drop(&mut self) {
        let n = &self.0.scroll_builds;
        n.set(n.get().saturating_sub(1));
    }
}

/// Runs `f`, which builds a scroll view's content.
pub(crate) fn building_scroll_content<R>(f: impl FnOnce() -> R) -> R {
    let checks = app_local::<OverlayChecks>();
    checks.scroll_builds.set(checks.scroll_builds.get() + 1);
    let _counted = ScrollBuild(checks);
    f()
}

/// Registers a dialog, and warns `DialogInScrollView` if a scroll view's content is being built. A
/// dialog that is built later inside a scroll view is not noticed.
pub(crate) fn note_dialog_build(state: &Rc<DialogState>) {
    let checks = app_local::<OverlayChecks>();
    if checks.scroll_builds.get() > 0 {
        warn("DialogInScrollView", 1);
    }
    let mut dialogs = checks.dialogs.borrow_mut();
    dialogs.retain(|w| w.strong_count() > 0);
    dialogs.push(Rc::downgrade(state));
}

pub(crate) fn a_dialog_shows() -> bool {
    let checks = app_local::<OverlayChecks>();
    let mut dialogs = checks.dialogs.borrow_mut();
    dialogs.retain(|w| w.strong_count() > 0);
    dialogs
        .iter()
        .any(|w| w.upgrade().is_some_and(|s| s.shown.get()))
}

/// Returns a test for whether an open dialog holds the user back from `e`.
///
/// A touch goes to what the last frame painted, so it can still reach a tab bar or a sidebar just
/// as a dialog opens. Such a control asks this in its handler. Controls inside the dialog are not
/// held back.
pub(crate) fn held_by_dialog(cx: &BuildCx, e: ElementId) -> impl Fn() -> bool + 'static {
    let behind = cx.behind_modal(e);
    move || a_dialog_shows() && behind()
}

/// Ends every dialog exit that is still running, because another dialog opens.
pub(crate) fn end_dialog_exits() {
    let checks = app_local::<OverlayChecks>();
    // An exit that ends writes signals, which must not run under the borrow.
    let all: Vec<Rc<DialogState>> = checks
        .dialogs
        .borrow()
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    for dialog in all {
        (dialog.end_exit)();
    }
}

/// Warns `DialogOverDialog` if another dialog still shows. Call it before the new dialog's `shown`
/// is set. A dialog built after its opener comes in once that one is gone, and does not warn.
pub(crate) fn note_dialog_opened() {
    if a_dialog_shows() {
        warn("DialogOverDialog", 1);
    }
}

/// Warns `SnackbarUnderDialog` if a dialog shows in the next frame. By then a dialog that the same
/// handler closes is gone, and one that it opens is there.
pub(crate) fn note_snackbar_shown() {
    after(0, || {
        if a_dialog_shows() {
            warn("SnackbarUnderDialog", 1);
        }
    });
}
