//! The window's DirectManipulation viewport on Windows: made with the window, in manual-update
//! mode, and released before the window is destroyed.
//!
//! The steps are Microsoft's ("Quickstart: Direct Manipulation" and the pages of
//! `IDirectManipulationManager`, `IDirectManipulationUpdateManager`,
//! `IDirectManipulationViewport` and `DIRECTMANIPULATION_VIEWPORT_OPTIONS` on learn.microsoft.com):
//! the manager from `CoCreateInstance` in the UI thread's apartment, its update manager, one
//! viewport for the window with the interaction and both translations and no inertia, manual
//! update, the event handler, the viewport's and the content's rectangles, `Enable`, then
//! `Activate` of the window. Its end is the other way round: `Disable`, `RemoveEventHandler`,
//! `Deactivate`, then the release of each object. Every call is on the window's thread.
//!
//! A step Windows refuses logs `limit=direct_manipulation` and leaves the window with no viewport:
//! the touchpad then scrolls as wheel steps, as before.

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

/// The line when Windows refuses a step of the viewport's making.
const LIMIT_LINE: &str = "limit=direct_manipulation";

/// The viewport's side, in px: its rectangle in the content's space. What a scroll reads is the
/// content's move, so the window's own size does not matter here.
const VIEWPORT_SIDE_PX: i32 = 1_000;

/// The viewports alive, and the `Update`s made, for the machine test.
#[cfg(test)]
pub(crate) static LIVE_VIEWPORTS: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
pub(crate) static UPDATES: AtomicUsize = AtomicUsize::new(0);

/// One window's viewport, until its end.
pub(crate) struct Win32Manipulation {
    parts: RefCell<Option<Parts>>,
}

/// Released in the order of the fields, as Microsoft's teardown does: the viewport and its
/// content before the manager.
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
    /// The viewport of `window`, which is this thread's and alive, on a thread in a COM apartment.
    /// With none when Windows refuses a step; its line goes to `errors`.
    pub(crate) fn start(window: HWND, errors: &Log) -> Win32Manipulation {
        let parts = make(window, errors);
        if parts.is_none() {
            errors(LIMIT_LINE);
        }
        Win32Manipulation {
            parts: RefCell::new(parts),
        }
    }

    /// The viewport, borrowed for one call that sends the window nothing and calls no handler
    /// method that borrows it.
    fn with<T>(&self, body: impl FnOnce(&Parts) -> T) -> Option<T> {
        let parts = self.parts.try_borrow().ok()?;
        parts.as_ref().map(body)
    }
}

/// The manager, the update manager, the viewport and its handler, each step as Microsoft's
/// quickstart orders them; `None` at the first refusal, with what was made released.
fn make(window: HWND, errors: &Log) -> Option<Parts> {
    // SAFETY: the thread is in an apartment (`start::win32`), and the class id is the manager's.
    let manager: IDirectManipulationManager =
        unsafe { CoCreateInstance(&DirectManipulationManager, None, CLSCTX_INPROC_SERVER) }.ok()?;
    // SAFETY: a live manager, on its thread.
    let updates = unsafe { manager.GetUpdateManager() }.ok()?;
    // SAFETY: a live manager, on its thread; `window` is this thread's and alive (the caller's
    // duty), and no frame information provider is passed.
    let viewport: IDirectManipulationViewport =
        unsafe { manager.CreateViewport(None::<&IDirectManipulationFrameInfoProvider>, window) }
            .ok()?;
    let configuration = DIRECTMANIPULATION_CONFIGURATION_INTERACTION
        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_X
        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_Y;
    let handler = new_handler(errors);
    // SAFETY: the viewport was just made on this thread, and the handler is a live one.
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
    // SAFETY: made on this thread, for the caller's window, which is alive.
    unsafe {
        if place(&parts).is_none() {
            // The handler is removed and what was made deactivated; the drop releases it.
            end(&parts);
            return None;
        }
    }
    Some(count(parts))
}

/// Sets the rectangles, enables the viewport at the content's centre and activates the window.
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
    // SAFETY: the caller's duty; each rectangle is a local the call reads.
    unsafe {
        parts.viewport.SetViewportRect(&viewport_rect).ok()?;
        parts.content.SetContentRect(&content_rect).ok()?;
        parts.viewport.Enable().ok()?;
        centre(parts)?;
        parts.manager.Activate(parts.window).ok()
    }
}

/// Puts the viewport at the content's centre, at once.
///
/// # Safety
/// As [`place`]'s.
unsafe fn centre(parts: &Parts) -> Option<()> {
    let half = (CONTENT_SIDE_PX / 2) as f32;
    let side = VIEWPORT_SIDE_PX as f32;
    // SAFETY: the caller's duty.
    unsafe {
        parts
            .viewport
            .ZoomToRect(half, half, half + side, half + side, false)
    }
    .ok()
}

/// The end of a viewport: disabled, its handler removed, the manager deactivated. Refusals are
/// passed over: the objects are released after all.
///
/// # Safety
/// As [`place`]'s.
unsafe fn end(parts: &Parts) {
    // SAFETY: the caller's duty.
    unsafe {
        let _ = parts.viewport.Disable();
        let _ = parts.viewport.RemoveEventHandler(parts.cookie);
        let _ = parts.manager.Deactivate(parts.window);
    }
}

/// The update manager's `Update`, with no frame information.
///
/// # Safety
/// As [`place`]'s.
unsafe fn update(parts: &Parts) {
    #[cfg(test)]
    UPDATES.fetch_add(1, Ordering::Relaxed);
    // SAFETY: the caller's duty.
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
        // SAFETY: made on this thread, for a window alive until `end` (the state's close path).
        self.with(|parts| unsafe { parts.viewport.SetContact(pointer_id) }.is_ok())
            .unwrap_or(false)
    }

    fn update(&self) -> ManipulationNews {
        self.with(|parts| {
            // SAFETY: as in `contact`. The handler's methods note only, and borrow no part.
            unsafe { update(parts) };
            let mut news = take(&parts.handler);
            // SAFETY: as in `contact`. The status read now is the truth, whatever was noted.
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
            // The jump to the centre is no move: its news goes.
            let _ = take(&parts.handler);
            let mut matrix = [0.0_f32; 6];
            // SAFETY: as in `contact`; a list of the six numbers the call writes.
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
        // SAFETY: as in `contact`; the window is not destroyed before this returns.
        unsafe { end(&parts) };
        // The handler's last reference goes with `parts`, after `RemoveEventHandler`.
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
