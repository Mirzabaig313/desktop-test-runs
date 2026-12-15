//! When a desktop host clears a sensitive clip: the decisions both desktop hosts share, over
//! the OS's owner token and sequence number for the clipboard.
//!
//! The policy holds the clear's deadline: [`SENSITIVE_CLIP_MS`] after the copy, the same 60 s
//! core and Android use. The host runs one OS timer of its own on [`ClipPolicy::deadline_ns`],
//! not the app's frame deadline, so the clear comes on time while the app is in the background
//! or its window is covered and draws no frame. Core's
//! [`PlatformRequest::ClearClipboard`](framebind_core::PlatformRequest::ClearClipboard), queued
//! by [`clipboard_copy`](framebind_core::clipboard_copy) in drawn frames, is a second trigger,
//! matched by the copy's serial; whichever comes first clears, and the other finds nothing
//! pending. The policy has no clock: the host passes the time, one monotonic clock for every
//! step.
//!
//! It remembers the serial of the last sensitive copy and the [`ClipOwnership`] the OS reported
//! right after it, and answers each moment that may clear the clip (the timer, core's request,
//! the exit, the return to the front) with a [`ClipDecision`] the host carries out. A clip is
//! ours while the OS reports the same owner token and sequence number; then a clear removes
//! only our clip, never one another app copied after it.
//!
//! The owner read and the clear are one step, so no other copy lands between them: on Windows
//! the host reads the owner and the sequence number inside its own `OpenClipboard`, and calls
//! `EmptyClipboard` before `CloseClipboard`; on X11 the clear is `SetSelectionOwner(None, t)`
//! with the time `t` the selection was taken, not `CurrentTime`, so the server ignores it once
//! another client took the selection later. The clear is never blind. Where the host cannot
//! read the owner (on Windows, `OpenClipboard` fails while another process holds the clipboard
//! open), the clip stays pending and due, with no deadline left to time, and the next readable
//! moment (the return to the front, the exit) decides it. The policy holds no clipboard text:
//! the host keeps and wipes its own copy.

use framebind_core::SENSITIVE_CLIP_MS;

/// How long a sensitive clip stays on the clipboard, in ns: core's [`SENSITIVE_CLIP_MS`].
const SENSITIVE_CLIP_NS: i64 = SENSITIVE_CLIP_MS as i64 * 1_000_000;

/// What the OS reports about the clipboard now, enough to tell our clip from any later one:
/// on Windows `GetClipboardOwner` and `GetClipboardSequenceNumber`; on X11 the `CLIPBOARD`
/// selection's owner window; on Wayland whether our data source is still the selection. A host
/// whose OS has no sequence number passes 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipOwnership {
    /// The clipboard's owner: a window or a data source of this process, or another's.
    pub owner: u64,
    /// The clipboard's change count; any copy, ours or another app's, moves it on.
    pub sequence: u64,
}

/// What the host does after a [`ClipPolicy`] step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipDecision {
    /// Empty the clipboard: it still holds our sensitive clip.
    Clear,
    /// Leave the clipboard as it is: nothing of ours is due, or the clip is no longer ours.
    Leave,
}

/// The sensitive clip waiting for its clear.
#[derive(Clone, Copy, Debug)]
struct Pending {
    serial: u64,
    ownership: ClipOwnership,
    /// When the clip expires, on the host's clock.
    deadline_ns: i64,
    /// The timer fired or core asked for the clear, and the owner could not be read then.
    due: bool,
}

/// The clear decisions and the deadline for the last sensitive copy. Pure and UI-thread only:
/// the host passes the time and what the OS reports, and carries out the [`ClipDecision`].
#[derive(Debug, Default)]
pub struct ClipPolicy {
    pending: Option<Pending>,
}

impl ClipPolicy {
    /// A policy with no clip waiting.
    pub const fn new() -> ClipPolicy {
        ClipPolicy { pending: None }
    }

    /// The clipboard took our copy with `serial` at `now_ns`, and the OS then reported
    /// `ownership`. A sensitive copy waits for its clear, due [`SENSITIVE_CLIP_MS`] later, and
    /// replaces any earlier one with its deadline. A plain copy replaced whatever clip came
    /// before it, so nothing waits any more.
    pub fn copied(&mut self, serial: u64, sensitive: bool, ownership: ClipOwnership, now_ns: i64) {
        self.pending = sensitive.then_some(Pending {
            serial,
            ownership,
            deadline_ns: now_ns.saturating_add(SENSITIVE_CLIP_NS),
            due: false,
        });
    }

    /// The host rendered our pending clip itself (Windows' delayed render on
    /// `WM_RENDERFORMAT`), and the OS then reported `ownership`: the clip stays ours under it.
    /// Nothing changes with no clip pending.
    pub fn rendered(&mut self, ownership: ClipOwnership) {
        if let Some(ref mut pending) = self.pending {
            pending.ownership = ownership;
        }
    }

    /// Another copy took the clipboard (Wayland's `cancelled`, X11's `SelectionClear`,
    /// Windows' `WM_DESTROYCLIPBOARD`): our clip is gone, so nothing waits any more.
    pub fn replaced(&mut self) {
        self.pending = None;
    }

    /// When the host's timer must fire: the pending clip's deadline. `None` with nothing
    /// pending, and once the clip is due (its clear came while the owner could not be read),
    /// since a timer would fire again at once; the return or the exit decides it then.
    pub fn deadline_ns(&self) -> Option<i64> {
        self.pending
            .filter(|pending| !pending.due)
            .map(|pending| pending.deadline_ns)
    }

    /// The host's timer fired at `now_ns`, with the clipboard's `ownership` now, or `None` when
    /// it cannot be read. Before the deadline (a timer of an earlier copy) it leaves the clip
    /// waiting. From the deadline on, it clears the clip while it is ours, leaves it when it is
    /// not (and stops waiting), and keeps it due when the owner cannot be read.
    pub fn expired(&mut self, now_ns: i64, now: Option<ClipOwnership>) -> ClipDecision {
        match self.pending {
            Some(ref mut pending) if now_ns >= pending.deadline_ns => {
                pending.due = true;
                self.decide(now)
            }
            _ => ClipDecision::Leave,
        }
    }

    /// Core's `ClearClipboard { serial }` came, with the clipboard's `ownership` now, or `None`
    /// when it cannot be read. A serial other than the last sensitive copy's leaves the clip.
    /// For that copy, whatever the deadline (core's 60 s start before the host's `copied`):
    /// clears it while it is ours, leaves it when it is not (and stops waiting), and keeps it
    /// due when the owner cannot be read.
    pub fn clear_requested(&mut self, serial: u64, now: Option<ClipOwnership>) -> ClipDecision {
        match self.pending {
            Some(ref mut pending) if pending.serial == serial => {
                pending.due = true;
                self.decide(now)
            }
            _ => ClipDecision::Leave,
        }
    }

    /// The app is closing, with the clipboard's `ownership` now: a sensitive clip still ours is
    /// cleared whether or not it is due, so a secret does not outlive the app on the clipboard.
    pub fn exiting(&mut self, now: Option<ClipOwnership>) -> ClipDecision {
        if self.pending.is_none() {
            return ClipDecision::Leave;
        }
        self.decide(now)
    }

    /// The app came back to the front, with the clipboard's `ownership` now: a clip whose clear
    /// came due while its owner could not be read is cleared once it reads as ours. A clip not
    /// yet due keeps waiting for the timer or core's request.
    pub fn returned(&mut self, now: Option<ClipOwnership>) -> ClipDecision {
        if !self.pending.is_some_and(|pending| pending.due) {
            return ClipDecision::Leave;
        }
        self.decide(now)
    }

    /// Whether a sensitive clip waits for its clear.
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Decides the pending clip against `now`: `Clear` while it is ours, `Leave` once it is
    /// not, and both end the wait; an unreadable owner leaves it pending.
    fn decide(&mut self, now: Option<ClipOwnership>) -> ClipDecision {
        let Some(pending) = self.pending else {
            return ClipDecision::Leave;
        };
        let Some(now) = now else {
            return ClipDecision::Leave;
        };
        self.pending = None;
        if now == pending.ownership {
            ClipDecision::Clear
        } else {
            ClipDecision::Leave
        }
    }
}

#[cfg(test)]
mod tests;
