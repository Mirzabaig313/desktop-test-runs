//! When a desktop host clears a sensitive clip.
//!
//! A clip is cleared [`SENSITIVE_CLIP_MS`] after its copy, by whichever comes first: the host's own
//! timer on [`ClipPolicy::deadline_ns`], which also runs while the app draws no frame, or core's
//! [`PlatformRequest::ClearClipboard`](framebind_core::PlatformRequest::ClearClipboard). It is also
//! cleared at exit.
//!
//! Only our own clip is ever cleared: the owner and the sequence number must be those that the OS
//! reported after the copy. The host must read them and clear in one step, or another app's copy
//! could land in between: on Windows inside one `OpenClipboard`, on X11 with `SetSelectionOwner`
//! and the time the selection was taken.
//!
//! If the owner cannot be read (`OpenClipboard` fails while another process has the clipboard
//! open), the clip stays due until the app returns to the front or exits.
//!
//! The policy has no clock and holds no clipboard text.

use framebind_core::SENSITIVE_CLIP_MS;

const SENSITIVE_CLIP_NS: i64 = SENSITIVE_CLIP_MS as i64 * 1_000_000;

/// What the OS reports about the clipboard: on Windows `GetClipboardOwner` and
/// `GetClipboardSequenceNumber`, on X11 the owner window of `CLIPBOARD`, on Wayland whether our
/// data source is still the selection. Without a sequence number, pass 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipOwnership {
    /// The clipboard's owner.
    pub owner: u64,
    /// A count that every copy changes.
    pub sequence: u64,
}

/// What the host does after a [`ClipPolicy`] step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipDecision {
    /// Empty the clipboard: it still holds our sensitive clip.
    Clear,
    /// Leave the clipboard as it is.
    Leave,
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    serial: u64,
    ownership: ClipOwnership,
    /// On the host's clock.
    deadline_ns: i64,
    /// Its clear was due, but the owner could not be read.
    due: bool,
}

/// Decides when to clear the last sensitive copy. The host passes the time from one monotonic clock
/// and what the OS reports.
#[derive(Debug, Default)]
pub struct ClipPolicy {
    pending: Option<Pending>,
}

impl ClipPolicy {
    /// A policy with nothing pending.
    pub const fn new() -> ClipPolicy {
        ClipPolicy { pending: None }
    }

    /// Our copy `serial` was placed at `now_ns`, and the OS then reported `ownership`. A sensitive
    /// copy starts a new wait. A plain one ends the wait, as it replaced the clip.
    pub fn copied(&mut self, serial: u64, sensitive: bool, ownership: ClipOwnership, now_ns: i64) {
        self.pending = sensitive.then_some(Pending {
            serial,
            ownership,
            deadline_ns: now_ns.saturating_add(SENSITIVE_CLIP_NS),
            due: false,
        });
    }

    /// The host rendered our pending clip on demand (Windows' `WM_RENDERFORMAT`), which changed its
    /// `ownership`.
    pub fn rendered(&mut self, ownership: ClipOwnership) {
        if let Some(ref mut pending) = self.pending {
            pending.ownership = ownership;
        }
    }

    /// Another copy took the clipboard (Wayland's `cancelled`, X11's `SelectionClear`, Windows'
    /// `WM_DESTROYCLIPBOARD`).
    pub fn replaced(&mut self) {
        self.pending = None;
    }

    /// When the host's timer must fire. `None` with nothing pending, and for a clip that is due
    /// already: a timer would fire again at once.
    pub fn deadline_ns(&self) -> Option<i64> {
        self.pending
            .filter(|pending| !pending.due)
            .map(|pending| pending.deadline_ns)
    }

    /// The host's timer fired. `now` is the clipboard's ownership, `None` if it cannot be read. A
    /// timer of an earlier copy is ignored.
    pub fn expired(&mut self, now_ns: i64, now: Option<ClipOwnership>) -> ClipDecision {
        match self.pending {
            Some(ref mut pending) if now_ns >= pending.deadline_ns => {
                pending.due = true;
                self.decide(now)
            }
            _ => ClipDecision::Leave,
        }
    }

    /// Core asked to clear the copy `serial`. Ignored for any other copy. The deadline does not
    /// matter, since core's 60 s start a little earlier.
    pub fn clear_requested(&mut self, serial: u64, now: Option<ClipOwnership>) -> ClipDecision {
        match self.pending {
            Some(ref mut pending) if pending.serial == serial => {
                pending.due = true;
                self.decide(now)
            }
            _ => ClipDecision::Leave,
        }
    }

    /// The app is closing. A sensitive clip of ours is cleared even if it is not due yet.
    pub fn exiting(&mut self, now: Option<ClipOwnership>) -> ClipDecision {
        if self.pending.is_none() {
            return ClipDecision::Leave;
        }
        self.decide(now)
    }

    /// The app came back to the front. Clears a clip that is due and whose owner could not be read
    /// before.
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

    /// Ends the wait and clears the clip if it is still ours. An unreadable owner keeps it pending.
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
