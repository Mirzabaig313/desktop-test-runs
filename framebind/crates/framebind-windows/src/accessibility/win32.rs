//! The window's `accesskit_windows::Adapter`.
//!
//! Its events are raised after the borrow has ended: they can send the window `WM_GETOBJECT`, which
//! borrows the adapter again.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use accesskit::{ActionRequest, TreeUpdate};
use accesskit_windows::Adapter;
use framebind_host::host::Log;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::{AccessibilityPort, ActionQueue, QueuedActions, WM_ACCESSIBILITY_ACTION};
use crate::window::win32::hwnd_of;

pub(crate) struct Win32Accessibility {
    /// The `HWND` as a number, since the action handler posts to it from other threads.
    hwnd: isize,
    adapter: RefCell<Option<Adapter>>,
    queue: ActionQueue,
    /// Cleared by `end`, before the window is destroyed. A late action then does not post to a
    /// window that got the same handle.
    open: Arc<AtomicBool>,
    errors: Log,
}

impl Win32Accessibility {
    /// Call this before the window handles any `WM_GETOBJECT`, as AccessKit requires.
    pub(crate) fn new(hwnd: isize, errors: &Log) -> Win32Accessibility {
        let a11y = Win32Accessibility {
            hwnd,
            adapter: RefCell::new(None),
            queue: ActionQueue::default(),
            open: Arc::new(AtomicBool::new(true)),
            errors: Arc::clone(errors),
        };
        a11y.adapter.replace(Some(a11y.make()));
        a11y
    }

    fn make(&self) -> Adapter {
        let key = self.hwnd;
        let open = Arc::clone(&self.open);
        let nudge = Arc::new(move || {
            if !open.load(Ordering::Acquire) {
                return;
            }
            // SAFETY: the message carries no pointer. A post that passed the check just before
            // `end` may reach a destroyed window, which refuses it, or a new one with the same
            // handle, which gets a `WM_APP + 2` it does not know.
            let _ = unsafe {
                PostMessageW(
                    Some(hwnd_of(key)),
                    WM_ACCESSIBILITY_ACTION,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        });
        let actions = QueuedActions {
            queue: self.queue.clone(),
            nudge,
            errors: Arc::clone(&self.errors),
        };
        // SAFETY: no argument. It reads this thread's focus.
        let focused = unsafe { GetFocus() } == hwnd_of(self.hwnd);
        Adapter::new(hwnd_of(self.hwnd), focused, actions)
    }
}

impl AccessibilityPort for Win32Accessibility {
    fn root_object(
        &self,
        wparam: usize,
        lparam: isize,
        initial: &mut dyn FnMut() -> Option<TreeUpdate>,
    ) -> Option<isize> {
        let answer = {
            let mut adapter = self.adapter.try_borrow_mut().ok()?;
            let mut activation = Activation(initial);
            adapter.as_mut()?.handle_wm_getobject(
                WPARAM(wparam),
                LPARAM(lparam),
                &mut activation,
            )?
        };
        let answer: LRESULT = answer.into();
        Some(answer.0)
    }

    fn update(&self, tree: TreeUpdate) {
        let events = match self.adapter.try_borrow_mut() {
            Ok(mut adapter) => adapter.as_mut().and_then(|a| a.update_if_active(|| tree)),
            Err(_) => None,
        };
        if let Some(events) = events {
            events.raise();
        }
    }

    fn focus(&self, focused: bool) {
        let events = match self.adapter.try_borrow_mut() {
            Ok(mut adapter) => adapter
                .as_mut()
                .and_then(|a| a.update_window_focus_state(focused)),
            Err(_) => None,
        };
        if let Some(events) = events {
            events.raise();
        }
    }

    fn fresh(&self) {
        let Ok(mut adapter) = self.adapter.try_borrow_mut() else {
            return;
        };
        let old = adapter.replace(self.make());
        drop(adapter);
        drop(old);
    }

    fn take_actions(&self) -> Vec<ActionRequest> {
        self.queue.take()
    }

    fn put_back(&self, requests: Vec<ActionRequest>) {
        self.queue.put_back(requests);
    }

    fn end(&self) {
        self.open.store(false, Ordering::Release);
        let old = match self.adapter.try_borrow_mut() {
            Ok(mut adapter) => adapter.take(),
            Err(_) => None,
        };
        drop(old);
    }
}

struct Activation<'a>(&'a mut dyn FnMut() -> Option<TreeUpdate>);

impl accesskit::ActivationHandler for Activation<'_> {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        (self.0)()
    }
}
