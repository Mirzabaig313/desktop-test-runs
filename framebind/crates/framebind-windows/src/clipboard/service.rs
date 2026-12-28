//! The window's clipboard: copies, pastes, and the clear of a sensitive clip.
//!
//! `EmptyClipboard` and `GetClipboardData` can send the window a message, which comes back into
//! [`ClipboardService::message`] before the call returns. No borrow is held across them.
//!
//! The host keeps the text of a sensitive clip only, until the clipboard is emptied or the window
//! closes. If a clear comes due while another process holds the clipboard open, the timer tries
//! again after [`FIRST_RETRY_MS`], then at doubling intervals up to [`LAST_RETRY_MS`]. The close
//! cannot wait for that and tries [`CLOSE_TRIES`] times in a row.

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

/// The text of our clip, shared with a render in progress and wiped when the last holder drops it.
struct Held {
    text: Rc<Zeroizing<Vec<u8>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Timer {
    Off,
    /// On the clipboard's clock, in ns.
    Deadline(i64),
    /// A due clear is tried again after this many ms.
    Retry(u32),
}

/// Used on the UI thread only. It has no `Debug`, since it holds clipboard text.
pub(crate) struct ClipboardService {
    decisions: RefCell<Clipboard>,
    held: RefCell<Option<Held>>,
    timer: Cell<Timer>,
    /// Inside our own `EmptyClipboard`.
    emptying: Cell<bool>,
}

impl ClipboardService {
    pub(crate) fn new(window: isize) -> ClipboardService {
        ClipboardService {
            decisions: RefCell::new(Clipboard::new(window)),
            held: RefCell::new(None),
            timer: Cell::new(Timer::Off),
            emptying: Cell::new(false),
        }
    }

    /// Carries out the clear, then the copy, then the paste.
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

    /// Handles a clipboard message. False for any other.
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

    /// The clear's timer fired, or the machine woke.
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
            // Early, or posted by another process. A Windows timer repeats, so it is set again for
            // the time left.
            self.timer.set(Timer::Off);
        }
        self.arm(port);
    }

    /// The app is in front again. A clear that came due while the owner could not be read is tried
    /// again.
    pub(crate) fn returned(&self, port: &dyn ClipboardPort) {
        self.decide(port, ClipPolicy::returned);
        self.arm(port);
    }

    /// The window closes: clears a sensitive clip that is still ours, and wipes the host's copy.
    pub(crate) fn exiting(&self, port: &dyn ClipboardPort) {
        self.decide_last(port, ClipPolicy::exiting);
        self.held.replace(None);
        if self.timer.replace(Timer::Off) != Timer::Off {
            port.set_timer(None);
        }
    }

    /// Puts `copy` on the clipboard and returns its serial if it stays there.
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
        // A plain copy's text is placed at once and never rendered later.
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
            // Nothing of a refused or half-placed copy stays.
            self.empty(port);
            self.held.replace(None);
        }
        port.close();
        if kept && sensitive {
            // The sequence number can change at the close.
            let (owner, sequence) = port.report();
            trace_clear(|| format!("copy: closed owner={owner:#x} sequence={sequence}"));
            self.decisions
                .borrow_mut()
                .closed(ownership(true, owner, sequence));
        }
        kept.then_some(serial)
    }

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

    /// Another app pastes our clip: hands its text to Windows.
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

    /// Asks the policy with the ownership read inside our own open, and clears before the close, so
    /// no other copy comes in between. Does nothing when no clip is pending.
    fn decide(
        &self,
        port: &dyn ClipboardPort,
        ask: impl FnOnce(&mut ClipPolicy, Option<ClipOwnership>) -> ClipDecision,
    ) {
        self.decide_in(port, 1, ask);
    }

    /// [`Self::decide`] where no later chance comes.
    fn decide_last(
        &self,
        port: &dyn ClipboardPort,
        ask: impl FnOnce(&mut ClipPolicy, Option<ClipOwnership>) -> ClipDecision,
    ) {
        self.decide_in(port, CLOSE_TRIES, ask);
    }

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

    /// Marks the `WM_DESTROYCLIPBOARD` it sends as ours.
    fn empty(&self, port: &dyn ClipboardPort) -> bool {
        self.emptying.set(true);
        let emptied = port.empty();
        self.emptying.set(false);
        emptied
    }

    /// Whether the clear came due while the clipboard could not be read.
    fn is_due(&self) -> bool {
        let policy = &self.decisions.borrow().policy;
        policy.is_pending() && policy.deadline_ns().is_none()
    }

    /// Sets the timer to what the policy waits for, or cancels it.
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

    /// If Windows refuses the timer, a sensitive clip is cleared at once instead of never.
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

    #[cfg(test)]
    pub(crate) fn holds_text(&self) -> bool {
        self.held.borrow().is_some()
    }
}
