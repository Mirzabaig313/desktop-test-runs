//! The text store's bookkeeping: its locks, its composing range, and what the text services have
//! yet to be told.
//!
//! A change of the field's text counts as the text service's own while one of its calls runs
//! ([`TextStore::service_call`]). Any other change is owed to it as a notice. Nothing about a
//! secret field is ever owed.
//!
//! A new field starts with nothing: what was owed for the old one is dropped, and the store serves
//! no field until the window has made the new context.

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

/// The text as the text services know it.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Known {
    /// `App::ime_revision`.
    revision: u64,
    /// In UTF-16 units.
    len: usize,
}

/// `Debug` prints no length and no range.
pub(crate) struct TextStore {
    pub(crate) locks: LockBook,
    pub(crate) composition: CompositionMap,
    /// Where the app wants the text services.
    focus: TsfFocus,
    /// Not yet told to the window.
    focus_owed: Option<FocusChange>,
    /// The app ended a composition that the text services still run.
    end_owed: bool,
    /// `None` without a field, and for a new one until it is read.
    known: Option<Known>,
    /// A method of the store runs.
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

    /// The focus for a key. It is [`TsfFocus::Nothing`] while a new field waits for its context,
    /// since the key would go through the old one.
    pub(crate) fn key_focus(&self) -> TsfFocus {
        if self.awaits_context() {
            return TsfFocus::Nothing;
        }
        self.focus
    }

    pub(crate) fn serves_field(&self) -> bool {
        self.focus.is_field() && !self.awaits_context()
    }

    /// Whether the window can now replace the old field's context. It has to wait while a lock is
    /// held.
    pub(crate) fn leaves_field(&self) -> bool {
        self.locks.held().is_none() && self.awaits_context()
    }

    /// Whether a new field has the focus and the window has not made its context.
    fn awaits_context(&self) -> bool {
        self.focus_owed.is_some_and(|owed| owed.fresh)
    }

    /// Marks the start (`true`) and the end of a store method.
    pub(crate) fn service_call(&mut self, running: bool) {
        self.service_call = running;
    }

    /// Handles the text input's requests and hands any other back. The touch keyboard follows the
    /// focus, so `ShowKeyboard` needs nothing.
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

    /// Records what the last call into the app changed in the field's text.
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

    /// The window moved, and the field with it.
    pub(crate) fn moved(&mut self) {
        if self.focus.is_field() {
            self.locks.app_changed(Change::Layout);
        }
    }

    /// Takes the work for the window. There is none while a text service holds a lock.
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

    /// The notices for the end of a lock.
    pub(crate) fn lock_notices(&mut self, len: usize) -> Option<Notices> {
        self.take_notices(len, self.focus_owed)
    }

    /// Drops the notices when a new field has the focus, since they are about the old one.
    fn take_notices(&mut self, len: usize, focus: Option<FocusChange>) -> Option<Notices> {
        let notices = self.locks.take_notices(len);
        notices.filter(|_| !focus.is_some_and(|change| change.fresh))
    }

    /// Handles the app's `focus`. If the same field starts its input again, its text or config
    /// changed: all of its text is owed, `len` units now, and a composition ends.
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
            // Inside its own call a text service knows the field's present length. Otherwise it
            // knows the one it was last told.
            let old_len = match self.known {
                Some(known) if !self.service_call => known.len,
                _ => len,
            };
            self.locks.app_changed(Change::Text { old_len });
            self.locks.app_changed(Change::Selection);
            self.end_composition();
        }
    }

    fn end_composition(&mut self) {
        if self.composition.is_composing() {
            self.composition.forget();
            self.end_owed = true;
        }
    }
}

/// The text store's calls on the driver.
pub(crate) trait StoreCalls {
    /// Runs a store method as the text service's own call. `body` returns whether a frame is
    /// wanted. A panic leaves the call marked as running, but the window closes after it.
    fn store_call(
        &mut self,
        body: &mut dyn FnMut(&mut HostCore, &mut TextStore) -> bool,
        now_ns: i64,
    ) -> NextWake;

    /// Takes the work for the window. `moved` says that the window has moved since the last call.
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
