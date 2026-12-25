//! The clipboard on Windows (desktop spec §9.1, `docs/host-contract.md` §8): what
//! `GetClipboardOwner` and `GetClipboardSequenceNumber` report as the owner the shared
//! [`ClipPolicy`] compares, which copies it can watch over, what the clipboard's messages ask of
//! the host, and which formats a copy places. The window carries the steps out through
//! [`ClipboardPort`] ([`service`]); `win32` is the port's Windows calls.
//!
//! A copy is one open of the clipboard (`OpenClipboard` to `CloseClipboard`), so no other app's
//! copy comes between its steps:
//!
//! 1. `EmptyClipboard`, which sends the window `WM_DESTROYCLIPBOARD` ([`ClipboardStep::Lost`])
//!    when the clip before was ours, so the host's copy of that one is wiped;
//! 2. the host stores its copy of the new text. Stored before step 1, the new copy is the one
//!    wiped;
//! 3. `SetClipboardData` for each of [`formats`]: a plain copy's text at once, and for a
//!    sensitive copy first the three formats that keep it out of Windows' clipboard history and
//!    cloud clipboard and ask monitors to skip it, then its text announced with no data (delayed
//!    rendering), so until another app pastes it the secret is only in this process;
//! 4. [`ownership`], then [`Clipboard::copied`] with it;
//! 5. for [`Copied::Refused`], or a format Windows did not take, `EmptyClipboard` again.
//!
//! When the open fails nothing was copied: the host calls neither [`Clipboard::copied`] nor
//! `App::confirm_copy`, and the clip that waits for its clear keeps waiting. The copy is
//! confirmed in the same step, so no `WM_CLIPBOARDUPDATE` listener is needed.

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
    /// The last step of the clipboard that failed on this thread, with Windows' last error after
    /// it (0 for a decision of the host's), so a machine test names where a copy stopped.
    pub(crate) static FAILED_STEP: std::cell::Cell<Option<(&'static str, u32)>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// The clear's steps on this thread, in order: numbers and names only, never clipboard text.
    pub(crate) static CLEAR_TRACE: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Adds a line to [`CLEAR_TRACE`], in tests only; `line` is never called otherwise.
pub(crate) fn trace_clear(line: impl FnOnce() -> String) {
    #[cfg(test)]
    CLEAR_TRACE.with(|trace| trace.borrow_mut().push(line()));
    #[cfg(not(test))]
    let _ = line;
}

/// Records, in tests only, that `step` failed with the last error `code`. Nothing otherwise.
pub(crate) fn note_failed_step(step: &'static str, code: u32) {
    #[cfg(test)]
    FAILED_STEP.with(|failed| failed.set(Some((step, code))));
    #[cfg(not(test))]
    let _ = (step, code);
}

pub(crate) const WM_RENDERFORMAT: u32 = 0x0305;
pub(crate) const WM_RENDERALLFORMATS: u32 = 0x0306;
pub(crate) const WM_DESTROYCLIPBOARD: u32 = 0x0307;

/// The power state changed; `wparam` says how.
pub(crate) const WM_POWERBROADCAST: u32 = 0x0218;
/// [`WM_POWERBROADCAST`]'s `wparam` when the machine woke from sleep or hibernation.
pub(crate) const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;

/// The clipboard format of UTF-16 text, the one format the host promises to render.
pub(crate) const CF_UNICODETEXT: u32 = 13;

/// The id of the clear's timer (`SetTimer`), beside the check run's. Any process can post a
/// `WM_TIMER` with it: the policy then finds the deadline not reached and changes nothing.
pub(crate) const CLIP_TIMER_ID: usize = 2;

/// The largest text a paste reads, in bytes: [`MAX_TEXT_UNITS`] UTF-16 units and the
/// terminating NUL. A block larger than this and [`BLOCK_SLACK_BYTES`] is refused before any
/// of it is read.
pub(crate) const MAX_PASTE_BLOCK_BYTES: usize = (MAX_TEXT_UNITS + 1) * 2;

/// How much more than it was asked for `GlobalSize` may report of a block ("may be larger than
/// the size requested"): the heap's granularity, 16 bytes on 64-bit Windows. A block of exactly
/// [`MAX_PASTE_BLOCK_BYTES`] is read with it.
pub(crate) const BLOCK_SLACK_BYTES: usize = 16;

/// `InSendMessageEx`'s flag for a message another thread sent and waits on.
pub(crate) const ISMEX_SEND: u32 = 0x1;

/// The first wait before the clear tries the clipboard again, when another process held it open
/// at the clip's deadline; each later wait doubles, up to [`LAST_RETRY_MS`].
pub(crate) const FIRST_RETRY_MS: u32 = 100;
/// The longest wait between two tries of a due clear.
pub(crate) const LAST_RETRY_MS: u32 = 5_000;
/// How many times the close and `WM_RENDERALLFORMATS` try to open the clipboard, where no later
/// chance comes, [`CLOSE_TRY_PAUSE_MS`] apart: at most 80 ms on the UI thread.
pub(crate) const CLOSE_TRIES: u32 = 5;
/// The pause between two of the close's tries.
pub(crate) const CLOSE_TRY_PAUSE_MS: u32 = 20;

/// The wait after `last_ms` before the next try of a due clear: [`FIRST_RETRY_MS`] first, then
/// twice the last, at most [`LAST_RETRY_MS`].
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

/// Whether a `WM_DESTROYCLIPBOARD` is Windows' own: sent from inside our own `EmptyClipboard`
/// (`emptying`, a call on this thread), or sent by another thread's (`in_send`, what
/// `InSendMessageEx` answers, holds [`ISMEX_SEND`]). Any process can post the message, which
/// would end the clear's wait; a posted one is neither and changes nothing.
pub(crate) const fn destroy_is_real(emptying: bool, in_send: u32) -> bool {
    emptying || in_send & ISMEX_SEND != 0
}

/// What `SetClipboardData` places, in the order [`formats`] gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    /// The registered format `ExcludeClipboardContentFromMonitorProcessing` (its data is not
    /// read): monitors are asked to skip the clip, which a monitor may ignore.
    ExcludeFromMonitors,
    /// `CanIncludeInClipboardHistory` with a `DWORD` 0: not in the history (Win+V).
    NoHistory,
    /// `CanUploadToCloudClipboard` with a `DWORD` 0: not to the cloud clipboard.
    NoCloud,
    /// [`CF_UNICODETEXT`] with the text, rendered now.
    Text,
    /// [`CF_UNICODETEXT`] with no data: Windows asks for it with `WM_RENDERFORMAT` when another
    /// app pastes.
    TextLater,
}

const SENSITIVE_FORMATS: [Format; 4] = [
    Format::ExcludeFromMonitors,
    Format::NoHistory,
    Format::NoCloud,
    Format::TextLater,
];
const PLAIN_FORMATS: [Format; 1] = [Format::Text];

/// The formats a copy places, in order: the three that keep a sensitive copy out of the history
/// come before its text, so a failure among them leaves no text to empty.
pub(crate) const fn formats(sensitive: bool) -> &'static [Format] {
    if sensitive {
        &SENSITIVE_FORMATS
    } else {
        &PLAIN_FORMATS
    }
}

/// `text` (UTF-8, as the app gave it) as the UTF-16 units of a clipboard block, the terminating
/// NUL last, with their count; `None` for bytes that are not UTF-8.
pub(crate) fn text_units(text: &[u8]) -> Option<(usize, impl Iterator<Item = u16>)> {
    let text = std::str::from_utf8(text).ok()?;
    let count = text.encode_utf16().count() + 1;
    Some((count, text.encode_utf16().chain(std::iter::once(0))))
}

/// How many UTF-16 units a paste reads from a block of `block_bytes` (`GlobalSize`): `None` past
/// [`MAX_PASTE_BLOCK_BYTES`] and its [`BLOCK_SLACK_BYTES`], so no oversized block is read at
/// all, and for 0, `GlobalSize`'s answer when it fails: a failed read, not an empty paste.
pub(crate) const fn paste_units(block_bytes: usize) -> Option<usize> {
    if block_bytes == 0 || block_bytes > MAX_PASTE_BLOCK_BYTES + BLOCK_SLACK_BYTES {
        None
    } else {
        Some(block_bytes / 2)
    }
}

/// The paste's text from a block's `units`: up to the first NUL (all of them without one), in a
/// buffer that wipes on drop. `None` past [`MAX_TEXT_UNITS`], and for units that are not UTF-16
/// (a lone surrogate): such text never reaches the app.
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

/// The wait of the clear's timer for a deadline at `deadline_ns`, at `now_ns`: whole ms rounded
/// up, so it never fires before the deadline on the same clock, at most `i32::MAX` (`SetTimer`'s
/// limit).
pub(crate) fn timer_delay_ms(deadline_ns: i64, now_ns: i64) -> u32 {
    let wait_ns = deadline_ns.saturating_sub(now_ns).max(0);
    let wait_ms = wait_ns.div_euclid(1_000_000) + i64::from(wait_ns.rem_euclid(1_000_000) != 0);
    u32::try_from(wait_ms.min(i64::from(i32::MAX))).unwrap_or(u32::MAX >> 1)
}

/// What the window's clipboard asks of Windows. Those marked so send the window a message before
/// they return, so the caller holds no borrow of the clipboard's state across them.
pub(crate) trait ClipboardPort {
    /// The host's window, as `GetClipboardOwner` names it.
    fn window(&self) -> isize;
    /// The clipboard's clock in ns: one that counts sleep (`GetTickCount64`), so the 60 s clear
    /// does not stretch over a suspend.
    fn now_ns(&self) -> i64;
    /// `OpenClipboard` for the window; false when another process holds it open.
    fn open(&self) -> bool;
    /// `EmptyClipboard`; false when Windows refused. **Sends `WM_DESTROYCLIPBOARD`** to the
    /// window when the clip was ours.
    fn empty(&self) -> bool;
    /// `CloseClipboard`.
    fn close(&self);
    /// `GetClipboardOwner` (0 for none) and `GetClipboardSequenceNumber`.
    fn report(&self) -> (isize, u32);
    /// `SetClipboardData` of `format`, with `text` for [`Format::Text`]; false when Windows did
    /// not take it.
    fn place(&self, format: Format, text: &[u8]) -> bool;
    /// The clipboard's text for a paste (`GetClipboardData` of [`CF_UNICODETEXT`]), checked by
    /// [`paste_units`] and [`paste_text`]; `None` when there is none or it is refused. **Sends
    /// `WM_RENDERFORMAT`** to the window when the clip is its own and not rendered.
    fn read_text(&self) -> Option<Zeroizing<Vec<u16>>>;
    /// Sets the clear's timer ([`CLIP_TIMER_ID`]) to fire in `delay_ms`, or cancels it with
    /// `None`; false when Windows refused to set it.
    fn set_timer(&self, delay_ms: Option<u32>) -> bool;
    /// `InSendMessageEx`'s answer for the message the window handles now ([`destroy_is_real`]).
    fn in_send(&self) -> u32;
    /// Blocks the UI thread for `ms`: only between the close's tries ([`CLOSE_TRIES`]).
    fn pause(&self, ms: u32);
}

/// The port of a window with no clipboard: nothing opens, so nothing is copied, cleared or read.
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

/// What Windows reports about the clipboard: the `owner` window (0 for none) and the `sequence`
/// number, read while the clipboard is open for the host (`opened`). `None` when it cannot be
/// read: another process holds the clipboard open, or the sequence number is 0, Windows' answer
/// to a process that may not read it.
///
/// `opened` is `OpenClipboard`'s answer, and for a [`ClipboardStep::RenderText`] it is true: the
/// app that pastes holds the clipboard open for the render, and the host makes no
/// `OpenClipboard` of its own there. At `WM_RENDERALLFORMATS` no app does, so there the host
/// opens the clipboard itself.
pub(crate) fn ownership(opened: bool, owner: isize, sequence: u32) -> Option<ClipOwnership> {
    (opened && sequence != 0).then(|| ClipOwnership {
        owner: window_token(owner),
        sequence: u64::from(sequence),
    })
}

/// A window handle as the policy's owner token.
const fn window_token(window: isize) -> u64 {
    window.cast_unsigned() as u64
}

/// Whether the host may keep a copy it just put on the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Copied {
    /// It stays, and a cut may delete its text.
    Kept,
    /// The host empties the clipboard in the same open and does not confirm the copy: it is
    /// sensitive, and no later clear could tell it from another app's.
    Refused,
}

/// What a clipboard message asks of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipboardStep {
    /// Another app pastes our sensitive clip: render its text now, then pass the new ownership
    /// to [`ClipPolicy::rendered`].
    RenderText,
    /// A format we did not promise, or a clip that is gone: render nothing.
    RenderNothing,
    /// The window is going with formats not rendered: render none of them, since a sensitive
    /// clip does not outlive the app, and clear the clip through [`ClipPolicy::exiting`].
    Close,
    /// The clipboard was emptied, by us or another app: wipe the host's copy.
    Lost,
}

/// The clipboard as the host's window knows it.
#[derive(Debug)]
pub(crate) struct Clipboard {
    window: u64,
    /// The clear's decisions and its deadline: the host calls it for its timer, core's clear
    /// request, the return to the front and the close, with [`ownership`]'s answer.
    pub(crate) policy: ClipPolicy,
}

impl Clipboard {
    /// The clipboard of the host's window `window`, with no clip of ours on it.
    pub(crate) const fn new(window: isize) -> Clipboard {
        Clipboard {
            window: window_token(window),
            policy: ClipPolicy::new(),
        }
    }

    /// The host put the copy `serial` on the clipboard at `now_ns`, and Windows then reported
    /// `report`, in the same open of the clipboard. Not called when the open failed. A sensitive copy is kept only when the report names our window: a clip recorded
    /// under another window's would be cleared while it is that app's.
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
            // The copy before it is gone from the clipboard either way.
            None => self.policy.replaced(),
        }
        if sensitive && ours.is_none() {
            Copied::Refused
        } else {
            Copied::Kept
        }
    }

    /// Our sensitive copy's clipboard was closed, and Windows then reported `report`. The clip is
    /// recorded under the number it has from then on, while the owner is still our window: the
    /// number read inside the copy's own open did not match at the deadline on Windows, which
    /// points to the number moving at `CloseClipboard` (the runs there: the timer's empty and
    /// close moved it by 1, a render inside `WM_RENDERFORMAT` by 0). The owner changes only at another `EmptyClipboard`, so another owner means
    /// another copy came after ours: nothing of ours waits any more. An unreadable report changes
    /// nothing.
    pub(crate) fn closed(&mut self, report: Option<ClipOwnership>) {
        match report {
            Some(report) if report.owner == self.window => self.policy.rendered(report),
            Some(_) => self.policy.replaced(),
            None => {}
        }
    }

    /// Decodes one clipboard message; `None` for any other. The message comes from inside the
    /// host's own `EmptyClipboard` too, so the host holds no borrow of this while it calls it.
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
