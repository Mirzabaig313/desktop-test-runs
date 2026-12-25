//! The window's clipboard: the requests carried out, the clip the host holds, the clear's timer,
//! and the clipboard's messages, through [`ClipboardPort`].
//!
//! The window calls it with its client free, and it holds no borrow of its own state across a
//! port call that sends the window a message (`EmptyClipboard`, `GetClipboardData`): the
//! message comes back into [`ClipboardService::message`] before the call returns.
//!
//! The host's copy of our clip is the one copy of its text in this process. It is wiped when
//! the clipboard is emptied (`WM_DESTROYCLIPBOARD`: another app's copy, our next copy, our
//! clear) and at the close. A sensitive clip's text reaches Windows only when another app pastes
//! it (`WM_RENDERFORMAT`); at `WM_RENDERALLFORMATS` nothing is rendered. A plain copy's text is
//! rendered at once and wiped as soon as it is placed: the host holds none.
//!
//! A clear that comes due while another process holds the clipboard open (a clipboard manager,
//! `rdpclip`) is tried again on the clear's timer, [`FIRST_RETRY_MS`] after, each wait twice the
//! last up to [`LAST_RETRY_MS`], until it clears or the clip is no longer ours; the UI thread
//! never waits for it. Only the close and `WM_RENDERALLFORMATS`, with no later chance, try
//! [`CLOSE_TRIES`] times in a row.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::ElementId;
use framebind_core::image::Zeroizing;
use framebind_host::clip_policy::{ClipDecision, ClipOwnership, ClipPolicy};

use super::requests::{ClipAnswers, ClipRequests, CopyRequest, Pasted};
use super::{
    CLOSE_TRIES, CLOSE_TRY_PAUSE_MS, Clipboard, ClipboardPort, ClipboardStep, Copied, Format,
    WM_DESTROYCLIPBOARD, destroy_is_real, formats, next_retry_ms, ownership, timer_delay_ms,
    trace_clear,
};
#[cfg(doc)]
use super::{FIRST_RETRY_MS, LAST_RETRY_MS};

/// Our clip's text, as the app gave it (UTF-8), shared with a render in progress; wiped when the
/// last holder drops.
struct Held {
    text: Rc<Zeroizing<Vec<u8>>>,
}

/// What the clear's timer is set to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Timer {
    Off,
    /// The pending clip's deadline, on the clipboard's clock.
    Deadline(i64),
    /// A due clear's next try, this many ms after the last.
    Retry(u32),
}

/// The window's clipboard (module docs). UI thread only. It has no `Debug`: it holds clipboard
/// text.
pub(crate) struct ClipboardService {
    decisions: RefCell<Clipboard>,
    held: RefCell<Option<Held>>,
    timer: Cell<Timer>,
    /// Inside our own `EmptyClipboard`, whose `WM_DESTROYCLIPBOARD` comes on this thread.
    emptying: Cell<bool>,
}

impl ClipboardService {
    /// The clipboard of the window `window`, with no clip of ours on it.
    pub(crate) fn new(window: isize) -> ClipboardService {
        ClipboardService {
            decisions: RefCell::new(Clipboard::new(window)),
            held: RefCell::new(None),
            timer: Cell::new(Timer::Off),
            emptying: Cell::new(false),
        }
    }

    /// Carries out `requests`: the clear, then the copy, then the paste's read, and hands back
    /// what the app is told.
    pub(crate) fn serve(&self, requests: ClipRequests, port: &dyn ClipboardPort) -> ClipAnswers {
        let ClipRequests { copy, clear, paste } = requests;
        if let Some(serial) = clear {
            self.decide(port, |policy, now| policy.clear_requested(serial, now));
        }
        let copied = copy.and_then(|copy| self.copy(copy, port));
        let pasted = paste.and_then(|target| self.paste(target, port));
        self.arm(port);
        ClipAnswers { copied, pasted }
    }

    /// One clipboard message of the window's; false for any other.
    pub(crate) fn message(&self, msg: u32, wparam: usize, port: &dyn ClipboardPort) -> bool {
        if msg == WM_DESTROYCLIPBOARD && !destroy_is_real(self.emptying.get(), port.in_send()) {
            // Posted, which any process can do: the clip and its clear stay.
            return true;
        }
        let Some(step) = self.decisions.borrow_mut().message(msg, wparam) else {
            return false;
        };
        match step {
            ClipboardStep::RenderText => self.render(port),
            ClipboardStep::RenderNothing => {}
            ClipboardStep::Close => {
                self.decide_last(port, ClipPolicy::exiting);
                self.arm(port);
            }
            ClipboardStep::Lost => {
                self.held.replace(None);
                self.arm(port);
            }
        }
        true
    }

    /// The clear's timer fired, or the machine woke: a sensitive clip still ours is cleared once
    /// its deadline passed, on the clipboard's clock, and a due clear is tried again.
    pub(crate) fn expired(&self, port: &dyn ClipboardPort) {
        trace_clear(|| {
            let deadline_ns = self.decisions.borrow().policy.deadline_ns();
            format!(
                "timer: fired now_ms={} deadline_ms={:?} timer={:?}",
                port.now_ns() / 1_000_000,
                deadline_ns.map(|deadline_ns| deadline_ns / 1_000_000),
                self.timer.get()
            )
        });
        if let Timer::Retry(last_ms) = self.timer.get() {
            self.decide(port, ClipPolicy::returned);
            if self.is_due() {
                self.set_timer(Timer::Retry(next_retry_ms(Some(last_ms))), port);
            } else {
                self.arm(port);
            }
            return;
        }
        let now_ns = port.now_ns();
        let due = self
            .decisions
            .borrow()
            .policy
            .deadline_ns()
            .is_some_and(|deadline_ns| now_ns >= deadline_ns);
        if due {
            self.decide(port, |policy, now| policy.expired(now_ns, now));
        } else {
            // Early, or a message another process posted: the timer is set again for the time
            // left, since a Windows timer repeats.
            self.timer.set(Timer::Off);
        }
        self.arm(port);
    }

    /// The app came back to the front: a clip whose clear came due while its owner could not be
    /// read is cleared once it reads as ours.
    pub(crate) fn returned(&self, port: &dyn ClipboardPort) {
        self.decide(port, ClipPolicy::returned);
        self.arm(port);
    }

    /// The window closes: a sensitive clip still ours is cleared, the timer cancelled, and the
    /// host's copy of any clip wiped.
    pub(crate) fn exiting(&self, port: &dyn ClipboardPort) {
        self.decide_last(port, ClipPolicy::exiting);
        self.held.replace(None);
        if self.timer.replace(Timer::Off) != Timer::Off {
            port.set_timer(None);
        }
    }

    /// Puts `copy` on the clipboard in one open of it (module docs of `clipboard`), and returns
    /// its serial when the app may be told it was taken. A copy refused or not placed is wiped
    /// and changes nothing of the clip before it, unless the clipboard was emptied for it.
    fn copy(&self, copy: CopyRequest, port: &dyn ClipboardPort) -> Option<u64> {
        if !port.open() {
            return None;
        }
        let CopyRequest {
            text,
            sensitive,
            serial,
        } = copy;
        let emptied = self.empty(port);
        let text = Rc::new(text);
        // Only a sensitive copy's text is rendered later; a plain one's is wiped once placed.
        self.held.replace(sensitive.then(|| Held {
            text: Rc::clone(&text),
        }));
        let placed = emptied
            && formats(sensitive)
                .iter()
                .all(|&format| port.place(format, &text));
        drop(text);
        let kept = placed && {
            let (owner, sequence) = port.report();
            trace_clear(|| format!("copy: in its open owner={owner:#x} sequence={sequence}"));
            let now_ns = port.now_ns();
            let report = ownership(true, owner, sequence);
            let copied = self
                .decisions
                .borrow_mut()
                .copied(serial, sensitive, report, now_ns);
            copied == Copied::Kept
        };
        if placed && !kept {
            super::note_failed_step("refused: the report does not name our window", 0);
        }
        if !kept {
            // A sensitive copy that is refused, or a half-placed one, does not stay: the empty
            // sends `WM_DESTROYCLIPBOARD`, which wipes the host's copy.
            self.empty(port);
            self.held.replace(None);
        }
        port.close();
        if kept && sensitive {
            // The sequence number the clip keeps is the one after the close (`Clipboard::closed`).
            let (owner, sequence) = port.report();
            trace_clear(|| format!("copy: closed owner={owner:#x} sequence={sequence}"));
            self.decisions
                .borrow_mut()
                .closed(ownership(true, owner, sequence));
        }
        kept.then_some(serial)
    }

    /// Reads the clipboard's text for a paste into `target`, in one open of it.
    fn paste(&self, target: Option<ElementId>, port: &dyn ClipboardPort) -> Option<Pasted> {
        if !port.open() {
            return None;
        }
        let units = port.read_text();
        port.close();
        Some(Pasted {
            target,
            units: units?,
        })
    }

    /// Another app pastes our clip: its text goes to Windows now, from the host's copy, and the
    /// ownership Windows reports after the render is the policy's.
    fn render(&self, port: &dyn ClipboardPort) {
        let Some(text) = self
            .held
            .borrow()
            .as_ref()
            .map(|held| Rc::clone(&held.text))
        else {
            return;
        };
        let rendered = port.place(Format::Text, &text);
        drop(text);
        let (owner, sequence) = port.report();
        if rendered && let Some(report) = ownership(true, owner, sequence) {
            self.decisions.borrow_mut().policy.rendered(report);
        }
    }

    /// Asks the policy with the clipboard's ownership read inside our own open of it, and clears
    /// before the close when it says so: the read and the clear are one step. Nothing opens with
    /// no clip pending; a clipboard that does not open is the unreadable `None`.
    fn decide(
        &self,
        port: &dyn ClipboardPort,
        ask: impl FnOnce(&mut ClipPolicy, Option<ClipOwnership>) -> ClipDecision,
    ) {
        self.decide_in(port, 1, ask);
    }

    /// [`Self::decide`] where no later chance comes (the close, `WM_RENDERALLFORMATS`): the open
    /// is tried [`CLOSE_TRIES`] times, [`CLOSE_TRY_PAUSE_MS`] apart.
    fn decide_last(
        &self,
        port: &dyn ClipboardPort,
        ask: impl FnOnce(&mut ClipPolicy, Option<ClipOwnership>) -> ClipDecision,
    ) {
        self.decide_in(port, CLOSE_TRIES, ask);
    }

    /// [`Self::decide`], with up to `tries` opens.
    fn decide_in(
        &self,
        port: &dyn ClipboardPort,
        tries: u32,
        ask: impl FnOnce(&mut ClipPolicy, Option<ClipOwnership>) -> ClipDecision,
    ) {
        if !self.decisions.borrow().policy.is_pending() {
            return;
        }
        let mut opened = port.open();
        for _ in 1..tries {
            if opened {
                break;
            }
            port.pause(CLOSE_TRY_PAUSE_MS);
            opened = port.open();
        }
        let (owner, sequence) = if opened { port.report() } else { (0, 0) };
        let report = ownership(opened, owner, sequence);
        let decision = ask(&mut self.decisions.borrow_mut().policy, report);
        trace_clear(|| {
            format!("decide: opened={opened} owner={owner:#x} sequence={sequence} {decision:?}")
        });
        if opened {
            if decision == ClipDecision::Clear {
                let emptied = self.empty(port);
                trace_clear(|| format!("empty: {emptied}"));
            }
            port.close();
        }
    }

    /// `EmptyClipboard`, marked as ours for the `WM_DESTROYCLIPBOARD` it sends.
    fn empty(&self, port: &dyn ClipboardPort) -> bool {
        self.emptying.set(true);
        let emptied = port.empty();
        self.emptying.set(false);
        emptied
    }

    /// Whether the clip's clear came due while the clipboard could not be read.
    fn is_due(&self) -> bool {
        let policy = &self.decisions.borrow().policy;
        policy.is_pending() && policy.deadline_ns().is_none()
    }

    /// Sets the clear's timer to the policy's deadline when it moved, to the first try again
    /// once the clear is due, or cancels it.
    fn arm(&self, port: &dyn ClipboardPort) {
        let wanted = if self.is_due() {
            if matches!(self.timer.get(), Timer::Retry(_)) {
                return;
            }
            Timer::Retry(next_retry_ms(None))
        } else {
            let deadline_ns = self.decisions.borrow().policy.deadline_ns();
            deadline_ns.map_or(Timer::Off, Timer::Deadline)
        };
        self.set_timer(wanted, port);
    }

    /// Sets the clear's timer to `wanted` when it changed. A timer Windows refuses clears a
    /// sensitive clip still ours now rather than leave it without its clear.
    fn set_timer(&self, wanted: Timer, port: &dyn ClipboardPort) {
        if wanted == self.timer.get() {
            return;
        }
        self.timer.set(wanted);
        let delay_ms = match wanted {
            Timer::Off => None,
            Timer::Deadline(deadline_ns) => Some(timer_delay_ms(deadline_ns, port.now_ns())),
            Timer::Retry(wait_ms) => Some(wait_ms),
        };
        if !port.set_timer(delay_ms) && delay_ms.is_some() {
            self.timer.set(Timer::Off);
            self.decide(port, ClipPolicy::exiting);
        }
    }

    /// Whether the host holds a copy of a clip's text.
    #[cfg(test)]
    pub(crate) fn holds_text(&self) -> bool {
        self.held.borrow().is_some()
    }
}
