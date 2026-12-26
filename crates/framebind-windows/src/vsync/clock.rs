//! The compositor's clock on Windows.

use std::time::Duration;

use framebind_host::host::Log;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{s, w};

use super::{CompositorClock, MAX_CLOCK_WAIT_MS, PAUSE_MS, WaitKind, Waited, compositor_waited};
use crate::event_loop::waits::now_ns;

/// `DWORD DCompositionWaitForCompositorClock(UINT count, const HANDLE *handles, DWORD ms)`
/// (`dcomp.h`).
type WaitForCompositorClock = unsafe extern "system" fn(u32, *const HANDLE, u32) -> u32;

/// The clock this Windows has: the compositor's own, or `None` for `DwmFlush`.
pub(crate) struct SystemClock(Option<WaitForCompositorClock>);

impl SystemClock {
    /// Looks for the compositor's clock, and says in `log` when this Windows has none. It is
    /// looked up at run time, not linked: a program linked to a function that Windows 10 lacks
    /// does not start there.
    pub(crate) fn find(log: &Log) -> SystemClock {
        let clock = find_compositor_clock();
        if let Some(line) = WaitKind::of(clock.is_some()).limit_line() {
            log(line);
        }
        SystemClock(clock)
    }

    /// The clock of a Windows without the compositor's: `DwmFlush`.
    #[cfg(test)]
    pub(crate) fn dwm_flush() -> SystemClock {
        SystemClock(None)
    }
}

impl CompositorClock for SystemClock {
    fn wait(&mut self) -> Waited {
        match self.0 {
            Some(wait) => {
                // SAFETY: `wait` is the function of `dcomp.h` (`find_compositor_clock`), in a
                // library that is never unloaded. It takes no handle, so none has to be open.
                compositor_waited(unsafe { wait(0, std::ptr::null(), MAX_CLOCK_WAIT_MS) })
            }
            // SAFETY: it takes nothing, and waits for the compositor's next frame.
            None => match unsafe { DwmFlush() } {
                Ok(()) => Waited::Ticked,
                Err(_) => Waited::Failed,
            },
        }
    }

    fn now_ns(&self) -> i64 {
        now_ns()
    }

    fn pause(&mut self) {
        std::thread::sleep(Duration::from_millis(PAUSE_MS));
    }
}

fn find_compositor_clock() -> Option<WaitForCompositorClock> {
    // SAFETY: the library is Windows' own, looked for in its system folder only, so no file beside
    // the program takes its place. The handle is never freed, so the function stays.
    let found = unsafe {
        let library = LoadLibraryExW(w!("dcomp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        GetProcAddress(library, s!("DCompositionWaitForCompositorClock"))?
    };
    // SAFETY: the function of this name has this signature (`dcomp.h`), and both are function
    // pointers of one size.
    Some(unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, WaitForCompositorClock>(found)
    })
}
