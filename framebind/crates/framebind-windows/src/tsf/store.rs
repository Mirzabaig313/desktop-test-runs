//! The text store's bookkeeping, kept in the shell's input beside the driver: the locks and the
//! composing range of `crate::tsf_map`, where the app's requests point the text services, the
//! field's text as they know it, and the work owed to the window.
//!
//! **The app's requests.** `StartInput` names the field and its kind ([`TsfFocus::of`]); one with
//! `focus_moved`, or one that changes the document manager, is a new field: its context starts
//! again, and what was owed of the old one is dropped. Until the window takes that work the store
//! serves no field ([`TextStore::serves_field`]): the text services still have the old context,
//! and a call through it is about the field before. A `StartInput` on the field that had the
//! focus says its text or config changed other than by the text services: the whole text and
//! the selection are owed, and their composition ends. `HideKeyboard` leaves the fields;
//! `SelectionChanged` owes the selection and the text's place, and, when the app's composing
//! range is gone while a text service composes, ends the composition. `ShowKeyboard` changes
//! nothing: the touch keyboard follows the focus.
//!
//! **The text as the text services know it** is the field's revision and length after the last
//! notice or edit of theirs. After every call into the app a new revision is a change of the
//! app's own, owed as the whole text; inside a call of a text service
//! ([`TextStore::service_call`]) it is the service's, owed nothing. A secret field is never
//! read: nothing of it is owed.

use std::fmt;

use framebind_core::{App, PlatformRequest};
use framebind_host::driver::Driver;
use framebind_host::host::{AccessibilitySync, HostCore};
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;

use super::methods::field_len;
use super::{FocusChange, TextWork, TsfFocus};
use crate::input::WindowsInput;
use crate::tsf_map::composition::CompositionMap;
use crate::tsf_map::lock::{Change, LockBook, Notices};

/// The field's text as the text services know it.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Known {
    /// `App::ime_revision`.
    revision: u64,
    /// Its length in UTF-16 units.
    len: usize,
}

/// The text store's bookkeeping (module docs).
///
/// Its `Debug` prints no length and no range.
pub(crate) struct TextStore {
    pub(crate) locks: LockBook,
    pub(crate) composition: CompositionMap,
    /// Where the app's last requests point the text services.
    focus: TsfFocus,
    /// The focus the window is not told yet.
    focus_owed: Option<FocusChange>,
    /// The app ended a composition the text services run.
    end_owed: bool,
    /// `None` while no field is served, and for a new field until it is read.
    known: Option<Known>,
    /// A method of the store runs: what the app changes now is the text service's own.
    service_call: bool,
}

impl fmt::Debug for TextStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextStore")
            .field("locks", &self.locks)
            .field("focus", &self.focus)
            .finish_non_exhaustive()
    }
}

impl TextStore {
    /// No field, nothing owed.
    pub(crate) fn new() -> TextStore {
        TextStore {
            locks: LockBook::default(),
            composition: CompositionMap::default(),
            focus: TsfFocus::Nothing,
            focus_owed: None,
            end_owed: false,
            known: None,
            service_call: false,
        }
    }

    /// Where the app's requests point the text services, for a key: nothing while a new field
    /// waits for its context, since the key would go through the context of the field before.
    pub(crate) fn key_focus(&self) -> TsfFocus {
        if self.awaits_context() {
            return TsfFocus::Nothing;
        }
        self.focus
    }

    /// Whether the store may serve the focused field: the app's requests point the text services
    /// at one, and it is not a new one that waits for its context.
    pub(crate) fn serves_field(&self) -> bool {
        self.focus.is_field() && !self.awaits_context()
    }

    /// Whether a new field waits for its context, which the window's next step can give it: no
    /// lock is held. The old field's context goes first.
    pub(crate) fn leaves_field(&self) -> bool {
        self.locks.held().is_none() && self.awaits_context()
    }

    /// Whether the app's focus is on a new field the window has not told the text services of:
    /// a call that comes now comes through the context of the field before.
    fn awaits_context(&self) -> bool {
        self.focus_owed.is_some_and(|owed| owed.fresh)
    }

    /// A method of the store starts (`true`) or returned (`false`).
    pub(crate) fn service_call(&mut self, running: bool) {
        self.service_call = running;
    }

    /// Takes one of the app's requests (module docs); one that is not the text input's comes
    /// back.
    pub(crate) fn request(&mut self, request: PlatformRequest) -> Option<PlatformRequest> {
        match request {
            PlatformRequest::StartInput {
                config,
                len_utf16,
                focus_moved,
                ..
            } => self.start(TsfFocus::of(&config), focus_moved, len_utf16),
            PlatformRequest::HideKeyboard => self.start(TsfFocus::Nothing, true, 0),
            PlatformRequest::SelectionChanged(selection) => {
                if self.focus.is_field() && !self.service_call {
                    self.locks.app_changed(Change::Selection);
                    self.locks.app_changed(Change::Layout);
                    if selection.composing.is_none() && self.composition.is_composing() {
                        self.end_composition();
                    }
                }
            }
            PlatformRequest::ShowKeyboard => {}
            other => return Some(other),
        }
        None
    }

    /// After every call into the app: a new revision of the served field is a change the text
    /// services are owed, unless one of them made it. No heap operation.
    pub(crate) fn after_app_call(&mut self, app: &App) {
        if !self.focus.is_field() {
            return;
        }
        let (Some(revision), Some((_, len))) = (app.ime_revision(), app.ime_selection()) else {
            return;
        };
        let now = Known { revision, len };
        if let Some(known) = self.known
            && known.revision != revision
            && !self.service_call
        {
            self.locks.app_changed(Change::Text { old_len: known.len });
            self.composition.forget_written();
        }
        self.known = Some(now);
    }

    /// The window moved on the screen: the field's place is owed.
    pub(crate) fn moved(&mut self) {
        if self.focus.is_field() {
            self.locks.app_changed(Change::Layout);
        }
    }

    /// The work for the window (module docs of `tsf`), taken, with the field `core` serves now.
    /// Nothing while a text service holds a lock: it waits for the lock's end. The notices of a
    /// field the window leaves are dropped. No heap operation.
    pub(crate) fn take_work(&mut self, core: &HostCore) -> TextWork {
        if self.locks.held().is_some() {
            return TextWork::default();
        }
        let len = field_len(core, self);
        let focus = self.focus_owed.take();
        let notices = self.take_notices(len, focus);
        TextWork {
            focus,
            end_compositions: std::mem::take(&mut self.end_owed),
            notices,
        }
    }

    /// The notices a lock's end owes, for a field of `len` units: none while a new field waits
    /// for its focus, which the next [`TextStore::take_work`] gives.
    pub(crate) fn lock_notices(&mut self, len: usize) -> Option<Notices> {
        self.take_notices(len, self.focus_owed)
    }

    /// The notices owed, taken; dropped when the text services move to a new field (`focus`),
    /// since they are about the field they leave. Nothing of a field not served is owed.
    fn take_notices(&mut self, len: usize, focus: Option<FocusChange>) -> Option<Notices> {
        let notices = self.locks.take_notices(len);
        notices.filter(|_| !focus.is_some_and(|change| change.fresh))
    }

    /// The app asked for `focus`: a new field (`moved`, or another document manager) starts
    /// again; the field that had it owes its whole text, `len` units now, and its selection, and
    /// a composition of the text services' ends.
    fn start(&mut self, focus: TsfFocus, moved: bool, len: usize) {
        let fresh = moved || focus.changes_manager(self.focus);
        if fresh || focus != self.focus {
            let fresh = fresh || self.focus_owed.is_some_and(|owed| owed.fresh);
            self.focus_owed = Some(FocusChange { focus, fresh });
        }
        self.focus = focus;
        if fresh {
            self.composition.forget();
            self.known = None;
            return;
        }
        if focus.is_field() {
            // Inside a call of a text service, the service knows the length its edit gave it,
            // the one the field has now; else the one it was last told.
            let old_len = match self.known {
                Some(known) if !self.service_call => known.len,
                _ => len,
            };
            self.locks.app_changed(Change::Text { old_len });
            self.locks.app_changed(Change::Selection);
            self.end_composition();
        }
    }

    /// The app's composition ended, or its input started again: the text services' ends too.
    fn end_composition(&mut self) {
        if self.composition.is_composing() {
            self.composition.forget();
            self.end_owed = true;
        }
    }
}

/// The text store's calls on the driver, as the window's client makes them.
pub(crate) trait StoreCalls {
    /// Runs `body`, one method of the store, on the core and the bookkeeping as a call of the
    /// text service's own: what the app changes in it is not owed back. `body` says whether a
    /// frame is wanted; the answer is what wakes the app next. A panic in `body` leaves the call
    /// marked running, and the window closes after it (`WindowState::store_method`).
    fn store_call(
        &mut self,
        body: &mut dyn FnMut(&mut HostCore, &mut TextStore) -> bool,
        now_ns: i64,
    ) -> NextWake;

    /// The work for the window, taken (`TextStore::take_work`); `moved` says the window moved
    /// on the screen since the last take.
    fn text_work(&mut self, moved: bool) -> TextWork;
}

impl<W: SurfaceWindow, A: AccessibilitySync> StoreCalls for Driver<W, WindowsInput, A> {
    fn store_call(
        &mut self,
        body: &mut dyn FnMut(&mut HostCore, &mut TextStore) -> bool,
        now_ns: i64,
    ) -> NextWake {
        self.shell_input.store.service_call(true);
        let wanted = body(&mut self.core, &mut self.shell_input.store);
        let next = self.input(wanted, now_ns);
        self.shell_input.store.service_call(false);
        next
    }

    fn text_work(&mut self, moved: bool) -> TextWork {
        let store = &mut self.shell_input.store;
        if moved {
            store.moved();
        }
        store.take_work(&self.core)
    }
}
