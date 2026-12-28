//! The window's DirectManipulation viewport:
//! <https://learn.microsoft.com/windows/win32/directmanipulation/direct-manipulation-portal>
//!
//! If Windows refuses a step, the window has no viewport and the touchpad scrolls with wheel
//! messages.

use std::cell::RefCell;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

use framebind_host::host::Log;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::DirectManipulation::{
    DIRECTMANIPULATION_CONFIGURATION_INTERACTION, DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_X,
    DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_Y,
    DIRECTMANIPULATION_VIEWPORT_OPTIONS_MANUALUPDATE, DirectManipulationManager,
    IDirectManipulationContent, IDirectManipulationFrameInfoProvider, IDirectManipulationManager,
    IDirectManipulationUpdateManager, IDirectManipulationViewport,
    IDirectManipulationViewportEventHandler,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};

use super::handler::{new_handler, take};
use super::{CONTENT_SIDE_PX, ManipulationNews, ManipulationPort, Status};

const LIMIT_LINE: &str = "limit=direct_manipulation";

/// The viewport's side in the content's space. Only the content's moves are read, so the window's
/// size does not matter.
const VIEWPORT_SIDE_PX: i32 = 1_000;

/// Counters for the machine test.
#[cfg(test)]
pub(crate) static LIVE_VIEWPORTS: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
pub(crate) static UPDATES: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Win32Manipulation {
    parts: RefCell<Option<Parts>>,
}

/// Dropped in field order: the viewport and its content before the manager.
struct Parts {
    viewport: IDirectManipulationViewport,
    content: IDirectManipulationContent,
    updates: IDirectManipulationUpdateManager,
    handler: IDirectManipulationViewportEventHandler,
    manager: IDirectManipulationManager,
    window: HWND,
    cookie: u32,
}

impl Win32Manipulation {
    /// `window` is alive and belongs to this thread, which is in a COM apartment.
    pub(crate) fn start(window: HWND, errors: &Log) -> Win32Manipulation {
        let parts = make(window, errors);
        if parts.is_none() {
            errors(LIMIT_LINE);
        }
        Win32Manipulation {
            parts: RefCell::new(parts),
        }
    }

    /// `body` must send the window nothing and call no method that borrows the viewport again.
    fn with<T>(&self, body: impl FnOnce(&Parts) -> T) -> Option<T> {
        let parts = self.parts.try_borrow().ok()?;
        parts.as_ref().map(body)
    }
}

/// `None` at the first step Windows refuses.
fn make(window: HWND, errors: &Log) -> Option<Parts> {
    // SAFETY: the thread is in an apartment (`start::win32`), and the class id is the manager's.
    let manager: IDirectManipulationManager =
        unsafe { CoCreateInstance(&DirectManipulationManager, None, CLSCTX_INPROC_SERVER) }.ok()?;
    // SAFETY: the manager is live and on its thread.
    let updates = unsafe { manager.GetUpdateManager() }.ok()?;
    // SAFETY: the manager is live and on its thread. `window` belongs to this thread and is alive.
    let viewport: IDirectManipulationViewport =
        unsafe { manager.CreateViewport(None::<&IDirectManipulationFrameInfoProvider>, window) }
            .ok()?;
    let configuration = DIRECTMANIPULATION_CONFIGURATION_INTERACTION
        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_X
        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_Y;
    let handler = new_handler(errors);
    // SAFETY: the viewport was just made on this thread, and the handler is live.
    let (cookie, content) = unsafe {
        viewport.ActivateConfiguration(configuration).ok()?;
        viewport
            .SetViewportOptions(DIRECTMANIPULATION_VIEWPORT_OPTIONS_MANUALUPDATE)
            .ok()?;
        let content: IDirectManipulationContent = viewport.GetPrimaryContent().ok()?;
        (
            viewport.AddEventHandler(Some(window), &handler).ok()?,
            content,
        )
    };
    let parts = Parts {
        viewport,
        content,
        updates,
        handler,
        manager,
        window,
        cookie,
    };
    // SAFETY: `parts` was made on this thread, for the caller's window, which is alive.
    unsafe {
        if place(&parts).is_none() {
            // Removes the handler, which the drop alone would not do.
            end(&parts);
            return None;
        }
    }
    Some(count(parts))
}

/// Sets the rectangles, enables the viewport and activates the window.
///
/// # Safety
/// `parts` was made on this thread, for a window that is alive.
unsafe fn place(parts: &Parts) -> Option<()> {
    let viewport_rect = RECT {
        left: 0,
        top: 0,
        right: VIEWPORT_SIDE_PX,
        bottom: VIEWPORT_SIDE_PX,
    };
    let content_rect = RECT {
        left: 0,
        top: 0,
        right: CONTENT_SIDE_PX,
        bottom: CONTENT_SIDE_PX,
    };
    // SAFETY: the caller upholds the contract. Each rectangle outlives its call.
    unsafe {
        parts.viewport.SetViewportRect(&viewport_rect).ok()?;
        parts.content.SetContentRect(&content_rect).ok()?;
        parts.viewport.Enable().ok()?;
        centre(parts)?;
        parts.manager.Activate(parts.window).ok()
    }
}

/// Puts the viewport at the content's centre.
///
/// # Safety
/// As for [`place`].
unsafe fn centre(parts: &Parts) -> Option<()> {
    let half = (CONTENT_SIDE_PX / 2) as f32;
    let side = VIEWPORT_SIDE_PX as f32;
    // SAFETY: the caller upholds the contract.
    unsafe {
        parts
            .viewport
            .ZoomToRect(half, half, half + side, half + side, false)
    }
    .ok()
}

/// Undoes [`place`]. Errors are ignored, since the objects are released anyway.
///
/// # Safety
/// As for [`place`].
unsafe fn end(parts: &Parts) {
    // SAFETY: the caller upholds the contract.
    unsafe {
        let _ = parts.viewport.Disable();
        let _ = parts.viewport.RemoveEventHandler(parts.cookie);
        let _ = parts.manager.Deactivate(parts.window);
    }
}

/// # Safety
/// As for [`place`].
unsafe fn update(parts: &Parts) {
    #[cfg(test)]
    UPDATES.fetch_add(1, Ordering::Relaxed);
    // SAFETY: the caller upholds the contract.
    let _ = unsafe {
        parts
            .updates
            .Update(None::<&IDirectManipulationFrameInfoProvider>)
    };
}

fn count(parts: Parts) -> Parts {
    #[cfg(test)]
    LIVE_VIEWPORTS.fetch_add(1, Ordering::Relaxed);
    parts
}

impl ManipulationPort for Win32Manipulation {
    fn contact(&self, pointer_id: u32) -> bool {
        // SAFETY: made on this thread, and the window is alive until `end`.
        self.with(|parts| unsafe { parts.viewport.SetContact(pointer_id) }.is_ok())
            .unwrap_or(false)
    }

    fn update(&self) -> ManipulationNews {
        self.with(|parts| {
            // SAFETY: as in `contact`. The handler's methods borrow no part.
            unsafe { update(parts) };
            let mut news = take(&parts.handler);
            // Asks for the status as well, which wins over what the handler recorded.
            // SAFETY: as in `contact`.
            if let Ok(status) = unsafe { parts.viewport.GetStatus() } {
                news.status = Some(Status::of(status.0));
            }
            news
        })
        .unwrap_or_default()
    }

    fn reset(&self) -> Option<(f32, f32)> {
        self.with(|parts| {
            // SAFETY: as in `contact`.
            unsafe {
                centre(parts)?;
                update(parts);
            }
            // The jump to the centre is not a move.
            let _ = take(&parts.handler);
            let mut matrix = [0.0_f32; 6];
            // SAFETY: as in `contact`. `matrix` has room for the six numbers.
            unsafe { parts.content.GetContentTransform(&mut matrix) }.ok()?;
            Some((matrix[4], matrix[5]))
        })
        .flatten()
    }

    fn end(&self) {
        let Ok(mut parts) = self.parts.try_borrow_mut() else {
            return;
        };
        let Some(parts) = parts.take() else {
            return;
        };
        // SAFETY: as in `contact`. The window is not destroyed before this returns.
        unsafe { end(&parts) };
        drop(parts);
        #[cfg(test)]
        LIVE_VIEWPORTS.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Drop for Win32Manipulation {
    fn drop(&mut self) {
        ManipulationPort::end(self);
    }
}
