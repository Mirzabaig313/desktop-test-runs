//! Warnings for the three overlay traps, which come from the framework having no
//! window-level overlay layer (open item O-62, `docs/specs/2026-11-13-components-plugins-future.md`
//! "A window-level overlay layer"): a dialog built inside a scroll view (it goes
//! when the box around it is scrolled out of view, and is still open), a snackbar shown while a
//! dialog is open (it paints above the scrim but cannot be reached), and a dialog that opens while another is open (a chained dialog built before
//! its opener leaves the focus on nothing when it closes).
//!
//! The same list of dialogs also serves the dialog's exit: a dialog that is on its way out
//! must not dim or take touches over a dialog that is open, so one that opens (or is open)
//! ends the other's exit at once ([`end_dialog_exits`], [`a_dialog_shows`]). And it says whether a
//! control beside a dialog's page has to wait for it ([`held_by_dialog`]).
//!
//! Each is a `framebind_core::warn` for the host's log, as `DialogButtonsCut` is. The state
//! they read is kept per app ([`OverlayChecks`], in `app_local`): a dialog of an app that is
//! gone does not count, and two apps alive on one thread do not see each other's dialogs or
//! scroll builds.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use framebind_core::{BuildCx, ElementId, after, app_local, warn};

/// The app's dialogs whose state is still held, and its scroll views building content now.
#[derive(Default)]
struct OverlayChecks {
    /// How many scroll views are building their content right now.
    scroll_builds: Cell<u32>,
    /// Every dialog built in this app whose state is still held. A dialog's state goes with
    /// its scope or its app (the closures that hold it are dropped), so a dialog that is gone
    /// never counts.
    dialogs: RefCell<Vec<Weak<DialogState>>>,
}

/// What the checks read of one dialog.
pub(crate) struct DialogState {
    /// The dialog shows: set when its overlay goes in, cleared when it comes out (in the
    /// flush after its `open` changes).
    pub(crate) shown: Cell<bool>,
    /// Ends the dialog's exit at once, when it has one running.
    pub(crate) end_exit: Box<dyn Fn()>,
}

/// Lowers the count of scroll views building when it drops, so an unwinding build leaves the
/// count right (guideline 54). It keeps the app's checks it counted in, so its drop needs no
/// runtime.
struct ScrollBuild(Rc<OverlayChecks>);

impl Drop for ScrollBuild {
    fn drop(&mut self) {
        let n = &self.0.scroll_builds;
        n.set(n.get().saturating_sub(1));
    }
}

/// Runs `f`, a scroll view's content build, counted as building inside a scroll view.
pub(crate) fn building_scroll_content<R>(f: impl FnOnce() -> R) -> R {
    let checks = app_local::<OverlayChecks>();
    checks.scroll_builds.set(checks.scroll_builds.get() + 1);
    let _counted = ScrollBuild(checks);
    f()
}

/// Called from a dialog's build with its state: warns `DialogInScrollView` when a scroll
/// view's content is being built (a dialog built later inside a scroll view, by
/// `bind_children` under it, is not seen), and keeps the state for the other checks.
pub(crate) fn note_dialog_build(state: &Rc<DialogState>) {
    let checks = app_local::<OverlayChecks>();
    if checks.scroll_builds.get() > 0 {
        warn("DialogInScrollView", 1);
    }
    let mut dialogs = checks.dialogs.borrow_mut();
    dialogs.retain(|w| w.strong_count() > 0);
    dialogs.push(Rc::downgrade(state));
}

/// Whether a dialog of this app whose state is still held passes `test`, dropping those that
/// are gone.
fn any_dialog(test: impl Fn(&DialogState) -> bool) -> bool {
    let checks = app_local::<OverlayChecks>();
    let mut dialogs = checks.dialogs.borrow_mut();
    dialogs.retain(|w| w.strong_count() > 0);
    dialogs
        .iter()
        .any(|w| w.upgrade().is_some_and(|s| test(&s)))
}

/// Whether a dialog of this app shows.
pub(crate) fn a_dialog_shows() -> bool {
    any_dialog(|s| s.shown.get())
}

/// A test of whether a dialog that shows holds the user back from `e`. A touch is
/// aimed at what the last frame painted, so one made as the dialog opens can still reach a tab bar or
/// a sidebar beside its page, and a control there asks before it acts. A control inside the dialog is
/// not held back, nor is one by a dialog whose page is covered. Ask in a handler: with no dialog open
/// it reads a short list, and else it walks the element tree.
pub(crate) fn held_by_dialog(cx: &BuildCx, e: ElementId) -> impl Fn() -> bool + 'static {
    let behind = cx.behind_modal(e);
    move || a_dialog_shows() && behind()
}

/// Ends the exit of every dialog of this app that is on its way out (see [`DialogState::end_exit`]).
/// Called when a dialog opens, after it has stopped counting as leaving itself.
pub(crate) fn end_dialog_exits() {
    let checks = app_local::<OverlayChecks>();
    // Collected first: an exit that ends writes signals, and must not run under the borrow.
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

/// Called when a dialog's overlay goes in, before its `shown` is set: warns
/// `DialogOverDialog` when another dialog still shows. A chained dialog built after its
/// opener comes in after the opener went out, in the same flush, so it does not warn; one
/// built before its opener comes in first, and does.
pub(crate) fn note_dialog_opened() {
    if any_dialog(|s| s.shown.get()) {
        warn("DialogOverDialog", 1);
    }
}

/// Called when a snackbar is shown: at the next frame, once the flush after the handler has
/// put dialogs in and out, warns `SnackbarUnderDialog` when a dialog shows. So a dialog that
/// the same handler closes (a dialog's action that shows a snackbar) does not count, and
/// one it opens does. The timer runs in the same app, so it reads the same app's dialogs.
pub(crate) fn note_snackbar_shown() {
    after(0, || {
        if any_dialog(|s| s.shown.get()) {
            warn("SnackbarUnderDialog", 1);
        }
    });
}
