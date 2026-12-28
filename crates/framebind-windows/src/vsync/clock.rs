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

/// `dcomp.h`: `DWORD DCompositionWaitForCompositorClock(UINT count, const HANDLE *handles, DWORD
/// ms)`.
type WaitForCompositorClock = unsafe extern "system" fn(u32, *const HANDLE, u32) -> u32;

/// `None` uses `DwmFlush`.
pub(crate) struct SystemClock(Option<WaitForCompositorClock>);

impl SystemClock {
    /// Looks for the compositor's clock and logs a line when there is none. A program linked to the
    /// function would not start on Windows 10, which does not have it.
    pub(crate) fn find(log: &Log) -> SystemClock {
        let clock = find_compositor_clock();
        if let Some(line) = WaitKind::of(clock.is_some()).limit_line() {
            log(line);
        }
        SystemClock(clock)
    }

    /// The clock of a Windows without the compositor's.
    #[cfg(test)]
    pub(crate) fn dwm_flush() -> SystemClock {
        SystemClock(None)
    }
}

impl CompositorClock for SystemClock {
    fn wait(&mut self) -> Waited {
        match self.0 {
            Some(wait) => {
                // SAFETY: `wait` is the function from `dcomp.h`, in a library that is never
                // unloaded. No handles are passed.
                compositor_waited(unsafe { wait(0, std::ptr::null(), MAX_CLOCK_WAIT_MS) })
            }
            // SAFETY: no argument.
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
    // SAFETY: the library is loaded from the system folder only, so no file beside the program
    // takes its place. It is never freed, so the function stays valid.
    let found = unsafe {
        let library = LoadLibraryExW(w!("dcomp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        GetProcAddress(library, s!("DCompositionWaitForCompositorClock"))?
    };
    // SAFETY: the type is the signature in `dcomp.h`, and both types are function pointers.
    Some(unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, WaitForCompositorClock>(found)
    })
}
