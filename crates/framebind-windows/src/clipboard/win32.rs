//! The clipboard's Win32 calls for one window ([`ClipboardPort`]): the open, the formats, the
//! data blocks, the owner and its number, the clear's timer and the clipboard's clock.
//!
//! A block handed to `SetClipboardData` is the system's from then on; one it refused is wiped
//! (all of `GlobalSize`'s bytes, with volatile writes) and freed here, since a refused render
//! holds the secret. A block read for a paste is the clipboard's: it is only read, under `GlobalLock`, and
//! its text is copied into a buffer that wipes on drop.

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

/// Records, in tests only, that `step` failed and Windows' last error after it.
fn failed(step: &'static str) {
    // SAFETY: no argument; it reads this thread's last error.
    note_failed_step(step, unsafe { GetLastError() }.0);
}

/// The name of `format`'s `SetClipboardData` step, for [`failed`] (the format's data, or a
/// failure of `GlobalAlloc`, `GlobalLock` or `RegisterClipboardFormatW` before it, is the step
/// that names itself).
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
    /// Added to the clipboard's clock on this thread, so a test reaches a deadline without
    /// waiting for it.
    pub(super) static CLOCK_OFFSET_NS: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

/// The clipboard of one window, by its number: it keeps nothing alive, and every call on a
/// window that is gone is refused by Windows.
pub(crate) struct Win32Clipboard {
    window: isize,
}

impl Win32Clipboard {
    /// The clipboard of the window `window` (its `HWND` as a number).
    pub(crate) const fn new(window: isize) -> Win32Clipboard {
        Win32Clipboard { window }
    }

    fn hwnd(&self) -> HWND {
        HWND(std::ptr::with_exposed_provenance_mut(
            self.window.cast_unsigned(),
        ))
    }
}

/// The name a registered format of `format` has, `None` for the text's.
fn registered_name(format: Format) -> Option<PCWSTR> {
    match format {
        Format::ExcludeFromMonitors => Some(w!("ExcludeClipboardContentFromMonitorProcessing")),
        Format::NoHistory => Some(w!("CanIncludeInClipboardHistory")),
        Format::NoCloud => Some(w!("CanUploadToCloudClipboard")),
        Format::Text | Format::TextLater => None,
    }
}

/// A movable block of `units`, which holds `count` of them; `None` when Windows refuses the
/// memory.
pub(super) fn block_of(count: usize, units: impl Iterator<Item = u16>) -> Option<HGLOBAL> {
    let bytes = count.checked_mul(2)?;
    // SAFETY: a plain allocation; the block is ours until `SetClipboardData` takes it.
    let Ok(block) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) }) else {
        failed("GlobalAlloc");
        return None;
    };
    // SAFETY: `block` was just made and is not freed; a null answer is checked below.
    let at = unsafe { GlobalLock(block) }.cast::<u16>();
    if at.is_null() {
        failed("GlobalLock");
        free(block);
        return None;
    }
    for (index, unit) in units.take(count).enumerate() {
        // SAFETY: the block holds `count` units (`bytes` above), `index` is below `count`, and a
        // movable block is aligned for any type.
        unsafe { at.add(index).write(unit) };
    }
    // SAFETY: locked once above. Its answer is an error once the lock count reaches 0, which is
    // the end wanted here.
    let _ = unsafe { GlobalUnlock(block) };
    Some(block)
}

/// Frees a block the clipboard did not take, wiped first.
fn free(block: HGLOBAL) {
    wipe(block);
    // SAFETY: `block` is ours, unlocked and freed once.
    let _ = unsafe { GlobalFree(Some(block)) };
}

/// Writes 0 over every byte of `block` (`GlobalSize`'s count, slack included), with volatile
/// writes the compiler keeps. A block that does not lock is left as it is: nothing was written
/// to it.
pub(super) fn wipe(block: HGLOBAL) {
    // SAFETY: `block` is ours and unlocked; 0 for a block Windows does not know.
    let bytes = unsafe { GlobalSize(block) };
    // SAFETY: as above; a null answer is checked below.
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

/// Hands `block` to the clipboard as `format_id`; a block it refuses is freed.
fn set_block(format: Format, format_id: u32, block: HGLOBAL) -> bool {
    // SAFETY: the clipboard is open for our window (the port's caller opens it, or the app that
    // pastes holds it open for `WM_RENDERFORMAT`). On success the block is the system's.
    let taken = unsafe { SetClipboardData(format_id, Some(HANDLE(block.0))) }.is_ok();
    if !taken {
        // Read before the wipe and the free change the last error.
        failed(place_step(format));
        free(block);
    }
    taken
}

/// `SetClipboardData` of `format`, with `text` for [`Format::Text`]; false when Windows did not
/// take it.
fn place_format(format: Format, text: &[u8]) -> bool {
    match format {
        Format::TextLater => {
            // Delayed rendering succeeds with a NULL handle, the same answer as a failure, which
            // the `windows` crate turns into `Err`: the last error, cleared before the call,
            // tells them apart (`SetClipboardData` on learn.microsoft.com: the return value is
            // "the handle to the data", and with `hMem` NULL there is none).
            // SAFETY: no pointer; it sets this thread's last error.
            unsafe { SetLastError(ERROR_SUCCESS) };
            // SAFETY: the clipboard is open for our window; no data is delayed rendering.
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
            // A `DWORD` 0, which each of the three is given.
            block_of(2, [0, 0].into_iter()).is_some_and(|block| set_block(format, format_id, block))
        }
    }
}

impl ClipboardPort for Win32Clipboard {
    fn window(&self) -> isize {
        self.window
    }

    fn now_ns(&self) -> i64 {
        // SAFETY: no argument; it counts the ms since the start, sleep and hibernation included.
        let ms = unsafe { GetTickCount64() };
        let now_ns = i64::try_from(ms)
            .unwrap_or(i64::MAX)
            .saturating_mul(1_000_000);
        #[cfg(test)]
        let now_ns = now_ns.saturating_add(CLOCK_OFFSET_NS.with(std::cell::Cell::get));
        now_ns
    }

    fn open(&self) -> bool {
        // SAFETY: the window is this thread's; a window that is gone is refused.
        let opened = unsafe { OpenClipboard(Some(self.hwnd())) }.is_ok();
        if !opened {
            failed("OpenClipboard");
        }
        opened
    }

    fn empty(&self) -> bool {
        // SAFETY: called with the clipboard open for our window. It sends `WM_DESTROYCLIPBOARD`
        // to the clip's owner, which may be our window: the caller holds no borrow of its state.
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
        // SAFETY: no argument. An error is no owner.
        let owner = unsafe { GetClipboardOwner() }.map_or(0, |hwnd| hwnd.0.expose_provenance());
        // SAFETY: no argument; 0 when the process may not read it.
        let sequence = unsafe { GetClipboardSequenceNumber() };
        (owner.cast_signed(), sequence)
    }

    fn place(&self, format: Format, text: &[u8]) -> bool {
        place_format(format, text)
    }

    fn read_text(&self) -> Option<Zeroizing<Vec<u16>>> {
        // SAFETY: called with the clipboard open for our window. When the clip is ours and not
        // rendered it sends `WM_RENDERFORMAT` to our window: the caller holds no borrow.
        let handle = unsafe { GetClipboardData(CF_UNICODETEXT) }.ok()?;
        let block = HGLOBAL(handle.0);
        // SAFETY: `block` is the clipboard's, valid while it stays open.
        let count = paste_units(unsafe { GlobalSize(block) })?;
        // SAFETY: as above; a null answer is checked below.
        let at = unsafe { GlobalLock(block) }.cast::<u16>().cast_const();
        if at.is_null() {
            return None;
        }
        // SAFETY: the block holds `GlobalSize` bytes, at least `count` units, aligned for any
        // type, and stays locked and unchanged until the unlock below.
        let units = unsafe { std::slice::from_raw_parts(at, count) };
        let text = paste_text(units);
        // SAFETY: locked once above.
        let _ = unsafe { GlobalUnlock(block) };
        text
    }

    fn set_timer(&self, delay_ms: Option<u32>) -> bool {
        match delay_ms {
            // SAFETY: the window is this thread's. It posts `WM_TIMER` later and sends nothing;
            // no routine is called. The same id replaces the timer before.
            Some(delay_ms) => unsafe {
                SetTimer(Some(self.hwnd()), CLIP_TIMER_ID, delay_ms, None) != 0
            },
            None => {
                // SAFETY: as above; a timer that is not set is refused, which is the end wanted.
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
