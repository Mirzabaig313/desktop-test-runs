//! The clipboard: which formats a copy places, when a sensitive clip is cleared, and which of the
//! clipboard's messages count.
//!
//! A copy happens inside one `OpenClipboard`, so no other app's copy comes between its steps:
//!
//! 1. `EmptyClipboard`. It sends the window `WM_DESTROYCLIPBOARD` when the last clip was ours,
//!    which wipes the host's copy of that one. The new text is stored only after it.
//! 2. `SetClipboardData` for each of [`formats`]. The text of a sensitive copy is only announced
//!    (delayed rendering), so it stays in this process until another app pastes it.
//! 3. [`Clipboard::copied`] with the [`ownership`] Windows reports.
//! 4. `EmptyClipboard` again if the copy was refused or a format was not taken.
//!
//! If the open fails, nothing was copied and a clip that waits for its clear keeps waiting.

use framebind_core::image::Zeroizing;
use framebind_host::clip_policy::{ClipOwnership, ClipPolicy};
use framebind_host::utf16::MAX_TEXT_UNITS;

pub(crate) mod requests;
pub(crate) mod service;
#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the clipboard's Win32 calls and its global memory blocks"
)]
pub(crate) mod win32;

#[cfg(test)]
mod tests;

#[cfg(test)]
thread_local! {
    /// The step that failed last on this thread, with Windows' last error (0 when the host
    /// refused).
    pub(crate) static FAILED_STEP: std::cell::Cell<Option<(&'static str, u32)>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// The steps of a clear, in order. Never holds clipboard text.
    pub(crate) static CLEAR_TRACE: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Records a line in tests. Otherwise `line` is not called.
pub(crate) fn trace_clear(line: impl FnOnce() -> String) {
    #[cfg(test)]
    CLEAR_TRACE.with(|trace| trace.borrow_mut().push(line()));
    #[cfg(not(test))]
    let _ = line;
}

/// Records a failed step in tests.
pub(crate) fn note_failed_step(step: &'static str, code: u32) {
    #[cfg(test)]
    FAILED_STEP.with(|failed| failed.set(Some((step, code))));
    #[cfg(not(test))]
    let _ = (step, code);
}

pub(crate) const WM_RENDERFORMAT: u32 = 0x0305;
pub(crate) const WM_RENDERALLFORMATS: u32 = 0x0306;
pub(crate) const WM_DESTROYCLIPBOARD: u32 = 0x0307;

pub(crate) const WM_POWERBROADCAST: u32 = 0x0218;
/// The machine woke from sleep or hibernation.
pub(crate) const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;

/// UTF-16 text.
pub(crate) const CF_UNICODETEXT: u32 = 13;

/// The clear's `SetTimer` id. Any process can post a `WM_TIMER` with it, so the deadline is checked
/// again when it arrives.
pub(crate) const CLIP_TIMER_ID: usize = 2;

/// The largest text a paste reads: [`MAX_TEXT_UNITS`] and the NUL.
pub(crate) const MAX_PASTE_BLOCK_BYTES: usize = (MAX_TEXT_UNITS + 1) * 2;

/// `GlobalSize` may report more than was asked for, up to the heap's granularity (16 bytes on
/// 64-bit Windows).
pub(crate) const BLOCK_SLACK_BYTES: usize = 16;

/// `InSendMessageEx`: another thread sent the message and waits.
pub(crate) const ISMEX_SEND: u32 = 0x1;

/// The first wait before a due clear is tried again while another process holds the clipboard open.
/// Each later wait doubles, up to [`LAST_RETRY_MS`].
pub(crate) const FIRST_RETRY_MS: u32 = 100;
pub(crate) const LAST_RETRY_MS: u32 = 5_000;
/// How often the close and `WM_RENDERALLFORMATS` try to open the clipboard, since no later chance
/// comes. With [`CLOSE_TRY_PAUSE_MS`] this blocks the UI thread for at most 80 ms.
pub(crate) const CLOSE_TRIES: u32 = 5;
pub(crate) const CLOSE_TRY_PAUSE_MS: u32 = 20;

pub(crate) const fn next_retry_ms(last_ms: Option<u32>) -> u32 {
    match last_ms {
        None => FIRST_RETRY_MS,
        Some(last_ms) => {
            let next = last_ms.saturating_mul(2);
            if next > LAST_RETRY_MS {
                LAST_RETRY_MS
            } else {
                next
            }
        }
    }
}

/// Whether a `WM_DESTROYCLIPBOARD` comes from Windows: from our own `EmptyClipboard` (`emptying`)
/// or sent by another thread's (`in_send`, the answer of `InSendMessageEx`). Any process can post
/// the message, and believing it would cancel the clear.
pub(crate) const fn destroy_is_real(emptying: bool, in_send: u32) -> bool {
    emptying || in_send & ISMEX_SEND != 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    /// `ExcludeClipboardContentFromMonitorProcessing`. Clipboard monitors may ignore it.
    ExcludeFromMonitors,
    /// `CanIncludeInClipboardHistory` = 0: not in the history (Win+V).
    NoHistory,
    /// `CanUploadToCloudClipboard` = 0.
    NoCloud,
    /// [`CF_UNICODETEXT`] with its data.
    Text,
    /// [`CF_UNICODETEXT`] without data. Windows sends `WM_RENDERFORMAT` when an app pastes.
    TextLater,
}

const SENSITIVE_FORMATS: [Format; 4] = [
    Format::ExcludeFromMonitors,
    Format::NoHistory,
    Format::NoCloud,
    Format::TextLater,
];
const PLAIN_FORMATS: [Format; 1] = [Format::Text];

/// The formats of a copy, in order. Those that keep a sensitive copy out of the history come before
/// its text, so a failure among them leaves no text behind.
pub(crate) const fn formats(sensitive: bool) -> &'static [Format] {
    if sensitive {
        &SENSITIVE_FORMATS
    } else {
        &PLAIN_FORMATS
    }
}

/// `text` as UTF-16 with a NUL at the end, and the number of units. `None` when it is not UTF-8.
pub(crate) fn text_units(text: &[u8]) -> Option<(usize, impl Iterator<Item = u16>)> {
    let text = std::str::from_utf8(text).ok()?;
    let count = text.encode_utf16().count() + 1;
    Some((count, text.encode_utf16().chain(std::iter::once(0))))
}

/// How many units a paste reads from a block of `block_bytes`. `None` when the block is too large,
/// and for 0, which is how `GlobalSize` reports a failure.
pub(crate) const fn paste_units(block_bytes: usize) -> Option<usize> {
    if block_bytes == 0 || block_bytes > MAX_PASTE_BLOCK_BYTES + BLOCK_SLACK_BYTES {
        None
    } else {
        Some(block_bytes / 2)
    }
}

/// The text up to the first NUL, or all of it without one. `None` when it is longer than
/// [`MAX_TEXT_UNITS`] or not valid UTF-16.
pub(crate) fn paste_text(units: &[u16]) -> Option<Zeroizing<Vec<u16>>> {
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    let text = units.get(..end)?;
    if text.len() > MAX_TEXT_UNITS || char::decode_utf16(text.iter().copied()).any(|c| c.is_err()) {
        return None;
    }
    let mut copy = Zeroizing::new(Vec::with_capacity(text.len()));
    copy.extend_from_slice(text);
    Some(copy)
}

/// Rounded up, so the timer never fires early. `SetTimer` takes at most `i32::MAX`.
pub(crate) fn timer_delay_ms(deadline_ns: i64, now_ns: i64) -> u32 {
    let wait_ns = deadline_ns.saturating_sub(now_ns).max(0);
    let wait_ms = wait_ns.div_euclid(1_000_000) + i64::from(wait_ns.rem_euclid(1_000_000) != 0);
    u32::try_from(wait_ms.min(i64::from(i32::MAX))).unwrap_or(u32::MAX >> 1)
}

/// The clipboard calls of a window. `empty` and `read_text` can send the window a message before
/// they return, so the caller must not hold a borrow of the clipboard's state across them.
pub(crate) trait ClipboardPort {
    fn window(&self) -> isize;
    /// A clock that counts sleep (`GetTickCount64`), so the clear does not wait longer after a
    /// suspend.
    fn now_ns(&self) -> i64;
    /// False when another process holds the clipboard open.
    fn open(&self) -> bool;
    /// Sends `WM_DESTROYCLIPBOARD` to the window when the clip was ours. False when Windows
    /// refused.
    fn empty(&self) -> bool;
    fn close(&self);
    /// The owner window (0 for none) and the sequence number.
    fn report(&self) -> (isize, u32);
    /// Places `format`. `text` is used by [`Format::Text`] only. False when Windows did not take
    /// it.
    fn place(&self, format: Format, text: &[u8]) -> bool;
    /// The clipboard's text, checked by [`paste_units`] and [`paste_text`]. Sends `WM_RENDERFORMAT`
    /// to the window when the clip is its own and not rendered yet.
    fn read_text(&self) -> Option<Zeroizing<Vec<u16>>>;
    /// Sets the clear's timer, or cancels it with `None`. False when Windows refused to set it.
    fn set_timer(&self, delay_ms: Option<u32>) -> bool;
    /// The answer of `InSendMessageEx` for the current message, see [`destroy_is_real`].
    fn in_send(&self) -> u32;
    /// Blocks the UI thread. Used between the close's tries only.
    fn pause(&self, ms: u32);
}

/// A window without a clipboard.
pub(crate) struct NoClipboard;

impl ClipboardPort for NoClipboard {
    fn window(&self) -> isize {
        0
    }
    fn now_ns(&self) -> i64 {
        0
    }
    fn open(&self) -> bool {
        false
    }
    fn empty(&self) -> bool {
        false
    }
    fn close(&self) {}
    fn report(&self) -> (isize, u32) {
        (0, 0)
    }
    fn place(&self, _: Format, _: &[u8]) -> bool {
        false
    }
    fn read_text(&self) -> Option<Zeroizing<Vec<u16>>> {
        None
    }
    fn set_timer(&self, _: Option<u32>) -> bool {
        true
    }
    fn in_send(&self) -> u32 {
        0
    }
    fn pause(&self, _: u32) {}
}

/// The `owner` window and the `sequence` number as the policy compares them. `None` when they
/// cannot be trusted: the clipboard is not open for the host, or the number is 0, which Windows
/// gives a process that may not read it.
///
/// During `WM_RENDERFORMAT` the pasting app holds the clipboard open, so `opened` is true there.
pub(crate) fn ownership(opened: bool, owner: isize, sequence: u32) -> Option<ClipOwnership> {
    (opened && sequence != 0).then(|| ClipOwnership {
        owner: window_token(owner),
        sequence: u64::from(sequence),
    })
}

const fn window_token(window: isize) -> u64 {
    window.cast_unsigned() as u64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Copied {
    Kept,
    /// It is sensitive and Windows does not name us as its owner, so no later clear could tell it
    /// from another app's. The host empties the clipboard and does not confirm the copy.
    Refused,
}

/// What the host does for a clipboard message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipboardStep {
    /// Another app pastes our sensitive clip.
    RenderText,
    RenderNothing,
    /// The window goes with a format not rendered. A sensitive clip does not outlive the app, so
    /// nothing is rendered and the clip is cleared.
    Close,
    /// The clipboard was emptied, by us or by another app: wipe the host's copy.
    Lost,
}

#[derive(Debug)]
pub(crate) struct Clipboard {
    window: u64,
    pub(crate) policy: ClipPolicy,
}

impl Clipboard {
    pub(crate) const fn new(window: isize) -> Clipboard {
        Clipboard {
            window: window_token(window),
            policy: ClipPolicy::new(),
        }
    }

    /// The copy `serial` is on the clipboard, and Windows gave `report` in the same open. A
    /// sensitive copy is kept only if the report names our window: otherwise its clear could hit
    /// another app's clip.
    pub(crate) fn copied(
        &mut self,
        serial: u64,
        sensitive: bool,
        report: Option<ClipOwnership>,
        now_ns: i64,
    ) -> Copied {
        let ours = report.filter(|report| report.owner == self.window);
        match ours {
            Some(ours) => self.policy.copied(serial, sensitive, ours, now_ns),
            // The copy before it is gone either way.
            None => self.policy.replaced(),
        }
        if sensitive && ours.is_none() {
            Copied::Refused
        } else {
            Copied::Kept
        }
    }

    /// Records a sensitive clip again after `CloseClipboard`, which can change the sequence number.
    /// Another owner means that another copy came after ours, so nothing waits for a clear any
    /// more.
    pub(crate) fn closed(&mut self, report: Option<ClipOwnership>) {
        match report {
            Some(report) if report.owner == self.window => self.policy.rendered(report),
            Some(_) => self.policy.replaced(),
            None => {}
        }
    }

    /// Decodes a clipboard message. It also arrives from inside our own `EmptyClipboard`.
    pub(crate) fn message(&mut self, msg: u32, wparam: usize) -> Option<ClipboardStep> {
        Some(match msg {
            WM_RENDERFORMAT if wparam == CF_UNICODETEXT as usize && self.policy.is_pending() => {
                ClipboardStep::RenderText
            }
            WM_RENDERFORMAT => ClipboardStep::RenderNothing,
            WM_RENDERALLFORMATS => ClipboardStep::Close,
            WM_DESTROYCLIPBOARD => {
                self.policy.replaced();
                ClipboardStep::Lost
            }
            _ => return None,
        })
    }
}
