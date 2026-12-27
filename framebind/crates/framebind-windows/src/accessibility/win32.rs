//! The window's adapter on Windows: `accesskit_windows::Adapter`, borrowed for one call of its
//! own at a time. Its answer to `WM_GETOBJECT` and its events go to UI Automation only after
//! the borrow ended, since both can send the window `WM_GETOBJECT` again.

use std::cell::RefCell;
use std::sync::Arc;

use accesskit::{ActionRequest, TreeUpdate};
use accesskit_windows::Adapter;
use framebind_host::host::Log;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::{AccessibilityPort, ActionQueue, QueuedActions, WM_ACCESSIBILITY_ACTION};

/// The window's adapter (module docs), `None` once ended.
pub(crate) struct Win32Accessibility {
    /// The window, as a number: the action handler posts to it from UI Automation's threads.
    hwnd: isize,
    adapter: RefCell<Option<Adapter>>,
    queue: ActionQueue,
    errors: Log,
}

fn hwnd_of(key: isize) -> HWND {
    HWND(std::ptr::with_exposed_provenance_mut(key.cast_unsigned()))
}

impl Win32Accessibility {
    /// The adapter of the window `hwnd` (its key), made before the window handles any
    /// `WM_GETOBJECT`, as AccessKit requires. It loads UI Automation's core and asks for no
    /// tree.
    pub(crate) fn new(hwnd: isize, errors: &Log) -> Win32Accessibility {
        let a11y = Win32Accessibility {
            hwnd,
            adapter: RefCell::new(None),
            queue: ActionQueue::default(),
            errors: Arc::clone(errors),
        };
        a11y.adapter.replace(Some(a11y.make()));
        a11y
    }

    fn make(&self) -> Adapter {
        let key = self.hwnd;
        let nudge = Arc::new(move || {
            // SAFETY: the message carries nothing, and a window that is gone is refused.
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
        // SAFETY: no argument; it reads this thread's focus.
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
        let fresh = self.make();
        let old = self.adapter.replace(Some(fresh));
        drop(old);
    }

    fn take_actions(&self) -> Vec<ActionRequest> {
        self.queue.take()
    }

    fn end(&self) {
        let old = self.adapter.take();
        drop(old);
    }
}

/// The first tree, from the window's client.
struct Activation<'a>(&'a mut dyn FnMut() -> Option<TreeUpdate>);

impl accesskit::ActivationHandler for Activation<'_> {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        (self.0)()
    }
}
