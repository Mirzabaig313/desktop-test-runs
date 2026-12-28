//! The Win32 calls behind [`ClipboardPort`].
//!
//! A block that `SetClipboardData` took belongs to the system. One it refused still holds the text,
//! so it is wiped and freed here.

use framebind_core::image::Zeroizing;
use windows::Win32::Foundation::{
    ERROR_SUCCESS, GetLastError, GlobalFree, HANDLE, HGLOBAL, HWND, SetLastError,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner,
    GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::WindowsAndMessaging::{InSendMessageEx, KillTimer, SetTimer};
use windows::core::{PCWSTR, w};

use super::{
    CF_UNICODETEXT, CLIP_TIMER_ID, ClipboardPort, Format, note_failed_step, paste_text,
    paste_units, text_units,
};
use crate::window::win32::hwnd_of;

/// Records a failed step and Windows' last error, in tests only.
fn failed(step: &'static str) {
    // SAFETY: no argument. It reads this thread's last error.
    note_failed_step(step, unsafe { GetLastError() }.0);
}

/// The step's name for [`failed`].
const fn place_step(format: Format) -> &'static str {
    match format {
        Format::ExcludeFromMonitors => {
            "SetClipboardData(ExcludeClipboardContentFromMonitorProcessing)"
        }
        Format::NoHistory => "SetClipboardData(CanIncludeInClipboardHistory)",
        Format::NoCloud => "SetClipboardData(CanUploadToCloudClipboard)",
        Format::Text => "SetClipboardData(CF_UNICODETEXT)",
        Format::TextLater => "SetClipboardData(CF_UNICODETEXT, NULL)",
    }
}

#[cfg(test)]
thread_local! {
    /// Added to the clock on this thread, so a test does not wait for a deadline.
    pub(super) static CLOCK_OFFSET_NS: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

/// The clipboard of one window. Windows refuses every call for a window that is gone.
pub(crate) struct Win32Clipboard {
    window: isize,
}

impl Win32Clipboard {
    /// `window` is the `HWND` as a number.
    pub(crate) const fn new(window: isize) -> Win32Clipboard {
        Win32Clipboard { window }
    }

    fn hwnd(&self) -> HWND {
        hwnd_of(self.window)
    }
}

/// `None` for text, which is a standard format.
fn registered_name(format: Format) -> Option<PCWSTR> {
    match format {
        Format::ExcludeFromMonitors => Some(w!("ExcludeClipboardContentFromMonitorProcessing")),
        Format::NoHistory => Some(w!("CanIncludeInClipboardHistory")),
        Format::NoCloud => Some(w!("CanUploadToCloudClipboard")),
        Format::Text | Format::TextLater => None,
    }
}

/// A movable block that holds `count` units.
pub(super) fn block_of(count: usize, units: impl Iterator<Item = u16>) -> Option<HGLOBAL> {
    let bytes = count.checked_mul(2)?;
    // SAFETY: a plain allocation. The block is ours until `SetClipboardData` takes it.
    let Ok(block) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) }) else {
        failed("GlobalAlloc");
        return None;
    };
    // SAFETY: `block` was just made. Null is checked below.
    let at = unsafe { GlobalLock(block) }.cast::<u16>();
    if at.is_null() {
        failed("GlobalLock");
        free(block);
        return None;
    }
    for (index, unit) in units.take(count).enumerate() {
        // SAFETY: the block holds `count` units, `index` is below `count`, and a movable block is
        // aligned for any type.
        unsafe { at.add(index).write(unit) };
    }
    // SAFETY: locked once above. The call reports an error when the lock count reaches 0, which is
    // expected here.
    let _ = unsafe { GlobalUnlock(block) };
    Some(block)
}

/// Wipes and frees a block that the clipboard did not take.
fn free(block: HGLOBAL) {
    wipe(block);
    // SAFETY: `block` is ours, unlocked, and freed once.
    let _ = unsafe { GlobalFree(Some(block)) };
}

/// Overwrites all of `GlobalSize`'s bytes with volatile writes, which the compiler keeps. A block
/// that cannot be locked is left as it is.
pub(super) fn wipe(block: HGLOBAL) {
    // SAFETY: `block` is ours and unlocked. The answer is 0 for a block Windows does not know.
    let bytes = unsafe { GlobalSize(block) };
    // SAFETY: as above. Null is checked below.
    let at = unsafe { GlobalLock(block) }.cast::<u8>();
    if at.is_null() {
        return;
    }
    for index in 0..bytes {
        // SAFETY: the block holds `bytes` bytes and is locked.
        unsafe { at.add(index).write_volatile(0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    // SAFETY: locked once above.
    let _ = unsafe { GlobalUnlock(block) };
}

/// Hands `block` to the clipboard, and frees it if it is refused.
fn set_block(format: Format, format_id: u32, block: HGLOBAL) -> bool {
    // SAFETY: the clipboard is open for our window, by the port's caller or, for `WM_RENDERFORMAT`,
    // by the app that pastes. On success the block is the system's.
    let taken = unsafe { SetClipboardData(format_id, Some(HANDLE(block.0))) }.is_ok();
    if !taken {
        // Read before the wipe and the free change the last error.
        failed(place_step(format));
        free(block);
    }
    taken
}

fn place_format(format: Format, text: &[u8]) -> bool {
    match format {
        Format::TextLater => {
            // With no data the call returns NULL on success too, which the `windows` crate turns
            // into `Err`. The last error, cleared first, tells the two apart:
            // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setclipboarddata
            // SAFETY: no pointer. It sets this thread's last error.
            unsafe { SetLastError(ERROR_SUCCESS) };
            // SAFETY: the clipboard is open for our window. No data means delayed rendering.
            let answer = unsafe { SetClipboardData(CF_UNICODETEXT, None) };
            // SAFETY: no argument.
            let placed = answer.is_ok() || unsafe { GetLastError() } == ERROR_SUCCESS;
            if !placed {
                failed(place_step(format));
            }
            placed
        }
        Format::Text => text_units(text)
            .and_then(|(count, units)| block_of(count, units))
            .is_some_and(|block| set_block(format, CF_UNICODETEXT, block)),
        _ => {
            let Some(name) = registered_name(format) else {
                return false;
            };
            // SAFETY: `name` is a NUL-terminated literal.
            let format_id = unsafe { RegisterClipboardFormatW(name) };
            if format_id == 0 {
                failed("RegisterClipboardFormatW");
                return false;
            }
            // A `DWORD` 0, the data of all three formats.
            block_of(2, [0, 0].into_iter()).is_some_and(|block| set_block(format, format_id, block))
        }
    }
}

impl ClipboardPort for Win32Clipboard {
    fn window(&self) -> isize {
        self.window
    }

    fn now_ns(&self) -> i64 {
        // SAFETY: no argument.
        let ms = unsafe { GetTickCount64() };
        let now_ns = i64::try_from(ms)
            .unwrap_or(i64::MAX)
            .saturating_mul(1_000_000);
        #[cfg(test)]
        let now_ns = now_ns.saturating_add(CLOCK_OFFSET_NS.with(std::cell::Cell::get));
        now_ns
    }

    fn open(&self) -> bool {
        // SAFETY: no pointer but the window's handle. Windows refuses a window that is gone.
        let opened = unsafe { OpenClipboard(Some(self.hwnd())) }.is_ok();
        if !opened {
            failed("OpenClipboard");
        }
        opened
    }

    fn empty(&self) -> bool {
        // SAFETY: the clipboard is open for our window. This can send our window
        // `WM_DESTROYCLIPBOARD`, so the caller holds no borrow of its state.
        let emptied = unsafe { EmptyClipboard() }.is_ok();
        if !emptied {
            failed("EmptyClipboard");
        }
        emptied
    }

    fn close(&self) {
        // SAFETY: called after the port's own `open`.
        let _ = unsafe { CloseClipboard() };
    }

    fn report(&self) -> (isize, u32) {
        // SAFETY: no argument. An error means no owner.
        let owner = unsafe { GetClipboardOwner() }.map_or(0, |hwnd| hwnd.0.expose_provenance());
        // SAFETY: no argument. The answer is 0 when the process may not read it.
        let sequence = unsafe { GetClipboardSequenceNumber() };
        (owner.cast_signed(), sequence)
    }

    fn place(&self, format: Format, text: &[u8]) -> bool {
        place_format(format, text)
    }

    fn read_text(&self) -> Option<Zeroizing<Vec<u16>>> {
        // SAFETY: the clipboard is open for our window. This can send our window `WM_RENDERFORMAT`,
        // so the caller holds no borrow of its state.
        let handle = unsafe { GetClipboardData(CF_UNICODETEXT) }.ok()?;
        let block = HGLOBAL(handle.0);
        // SAFETY: `block` is the clipboard's and valid while it stays open.
        let count = paste_units(unsafe { GlobalSize(block) })?;
        // SAFETY: as above. Null is checked below.
        let at = unsafe { GlobalLock(block) }.cast::<u16>().cast_const();
        if at.is_null() {
            return None;
        }
        // SAFETY: the block holds at least `count` units, is aligned for any type, and stays locked
        // and unchanged until the unlock below.
        let units = unsafe { std::slice::from_raw_parts(at, count) };
        let text = paste_text(units);
        // SAFETY: locked once above.
        let _ = unsafe { GlobalUnlock(block) };
        text
    }

    fn set_timer(&self, delay_ms: Option<u32>) -> bool {
        match delay_ms {
            // SAFETY: the window is this thread's, and no callback is passed. The same id replaces
            // the timer before.
            Some(delay_ms) => unsafe {
                SetTimer(Some(self.hwnd()), CLIP_TIMER_ID, delay_ms, None) != 0
            },
            None => {
                // SAFETY: as above. Cancelling a timer that is not set fails without harm.
                let _ = unsafe { KillTimer(Some(self.hwnd()), CLIP_TIMER_ID) };
                true
            }
        }
    }

    fn in_send(&self) -> u32 {
        // SAFETY: the reserved argument is null, as the call asks.
        unsafe { InSendMessageEx(None) }
    }

    fn pause(&self, ms: u32) {
        std::thread::sleep(std::time::Duration::from_millis(u64::from(ms)));
    }
}
