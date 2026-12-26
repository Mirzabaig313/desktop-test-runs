//! Spoken announcements: [`announce`] asks screen readers to speak a message ("Copied", an
//! error, a dialog that opened) without the user moving to anything.
//!
//! An announcement travels in the accessibility tree the platform adapter already carries.
//! The next tree build ([`App::accessibility_tree`](crate::App::accessibility_tree)) hands it
//! over as a node of its own under the window root: a [`Live`](accesskit::Live) label with the
//! text as its value, no size and no action, on a node id never used before, so a service hears
//! every one, the same text twice in a row too. An adapter speaks a live node when it is added
//! (or its text changes), so that build raises the announcement once.
//!
//! The node then stays, unchanged (same id, text and politeness: no second event), in every
//! build for [`ANNOUNCE_KEEP_MS`]: a screen reader fetches the node after the event reaches
//! it, and a node already gone by then says nothing. That time counts from the first frame
//! after the hand-over (a timer that asks for no frame before it is due, never early). When it
//! is over, the timer marks the tree changed (a [routine](crate::AccessibilityChange::Routine)
//! change), and the next build leaves the node out, which raises nothing.
//!
//! An announcement made is an [urgent](crate::AccessibilityChange::Urgent) change: a platform
//! sends it on the frame it happens, with anything it was holding back.
//!
//! The text is never logged (`Debug` shows its urgency and length). The copy kept here is
//! wiped when its node leaves the tree handed to the adapter: at most about
//! [`ANNOUNCE_KEEP_MS`] plus one of the platform's intervals after its first hand-over, or at
//! once when it is dropped (a burst past [`MAX_ANNOUNCEMENTS`], accessibility turned off, the
//! lock path, the app going to the background, the app gone). The adapter's own copy goes with
//! the node.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

use accesskit::NodeId;

use crate::animation::{Timer, after_without_lead};
use crate::element::wipe;
use crate::reactive::{Scope, extension};

/// How a screen reader treats an [announcement](announce).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Urgency {
    /// Spoken once the reader finishes what it is saying ("Copied", "Saved").
    Polite,
    /// Spoken at once, cutting off what the reader is saying (an error that blocks the user).
    Assertive,
}

/// Announcements kept at most, those waiting for a build and those still shown together; past
/// this, the oldest shown one goes first, then the oldest waiting one (each wiped).
pub(crate) const MAX_ANNOUNCEMENTS: usize = 4;

/// The longest text kept, in `char`s; the rest is cut off (and wiped). A message, not a page.
pub(crate) const MAX_ANNOUNCE_CHARS: usize = 1_000;

/// How long a handed-over announcement stays in the tree, counted from the first frame after
/// its hand-over.
///
/// The timer is armed by the build, which runs outside a frame, so it counts from the next
/// frame's time: never early, even when the last frame was long ago, at the cost of one extra
/// (empty) frame per build that hands announcements over. Then nothing ticks until it fires.
/// The build after it fires leaves the node out: that build itself is the "later build" that
/// carried the node past its first one, so no second update is needed to remove it.
pub(crate) const ANNOUNCE_KEEP_MS: u16 = 1_000;

/// One announcement. Its text is wiped when it drops.
pub(crate) struct Announcement {
    text: String,
    urgency: Urgency,
}

impl Announcement {
    /// `text` cut to [`MAX_ANNOUNCE_CHARS`] at a `char` boundary. A longer text is copied
    /// shorter and wiped whole.
    fn new(mut text: String, urgency: Urgency) -> Announcement {
        if let Some((cut, _)) = text.char_indices().nth(MAX_ANNOUNCE_CHARS) {
            let kept = text[..cut].to_owned();
            wipe(&mut text);
            text = kept;
        }
        Announcement { text, urgency }
    }
}

impl Drop for Announcement {
    fn drop(&mut self) {
        wipe(&mut self.text);
    }
}

impl fmt::Debug for Announcement {
    /// The urgency and the length, never the text.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Announcement")
            .field("urgency", &self.urgency)
            .field("len", &self.text.len())
            .finish()
    }
}

/// A handed-over announcement, kept in the tree until its timer says it may go.
#[derive(Debug)]
pub(crate) struct Shown {
    announcement: Announcement,
    id: NodeId,
    /// Fires [`ANNOUNCE_KEEP_MS`] after the first frame after the hand-over.
    timer: Timer,
    /// The timer fired: the next build leaves the node out.
    expired: bool,
}

/// The runtime's announcements (a runtime extension, as the plugin side is, so widget code
/// reaches it with no `App`). UI thread only.
///
/// Each text is wiped when its node leaves the tree handed to the adapter (at most about
/// [`ANNOUNCE_KEEP_MS`] plus one interval after its first hand-over), or at once when it is
/// dropped unshown or early.
#[derive(Default, Debug)]
pub(crate) struct Announcer {
    /// Whether an accessibility service is active (see
    /// [`App::set_accessibility_active`](crate::App::set_accessibility_active)). While it is
    /// not, nothing is kept.
    active: Cell<bool>,
    /// The app is in the background (see
    /// [`App::set_foreground`](crate::App::set_foreground)): nothing is kept, as no timer would
    /// fire to take a shown one out again.
    background: Cell<bool>,
    /// Made since the last build, oldest first.
    pending: RefCell<VecDeque<Announcement>>,
    /// Handed over and still in the tree, oldest first. With `pending`, at most
    /// [`MAX_ANNOUNCEMENTS`].
    shown: RefCell<VecDeque<Shown>>,
}

impl Announcer {
    /// Keeps `announcement` for the next build, when a service is active, the app is in the
    /// foreground and it says something; else it drops (wiped). Past [`MAX_ANNOUNCEMENTS`],
    /// the oldest shown one goes, else the oldest waiting one. Inside the runtime.
    fn push(&self, announcement: Announcement) {
        if !self.active.get() || self.background.get() || announcement.text.is_empty() {
            return;
        }
        if self.pending.borrow().len() + self.shown.borrow().len() >= MAX_ANNOUNCEMENTS {
            let oldest = self.shown.borrow_mut().pop_front();
            match oldest {
                Some(shown) => shown.timer.cancel(),
                None => drop(self.pending.borrow_mut().pop_front()),
            }
        }
        self.pending.borrow_mut().push_back(announcement);
    }

    /// See [`App::set_accessibility_active`](crate::App::set_accessibility_active). Inside the
    /// runtime.
    pub(crate) fn set_active(&self, active: bool) {
        self.active.set(active);
        if !active {
            self.clear();
        }
    }

    /// Whether the app is in the foreground. Nothing is kept while it is not (the caller drops
    /// what was kept).
    pub(crate) fn set_foreground(&self, foreground: bool) {
        self.background.set(!foreground);
    }

    /// Drops (wipes) every announcement, waiting or shown, and cancels their timers. True
    /// when one was shown: the tree changes. Inside the runtime.
    pub(crate) fn clear(&self) -> bool {
        // Taken out first: the cancels and drops run with no borrow held.
        drop(std::mem::take(&mut *self.pending.borrow_mut()));
        let shown = std::mem::take(&mut *self.shown.borrow_mut());
        let any = !shown.is_empty();
        for s in shown {
            s.timer.cancel();
        }
        any
    }

    /// Whether an announcement waits for the next build.
    pub(crate) fn has_pending(&self) -> bool {
        !self.pending.borrow().is_empty()
    }

    /// How many wait for the next build.
    pub(crate) fn pending_len(&self) -> usize {
        self.pending.borrow().len()
    }

    /// Whether a shown announcement's time is over: the next build leaves it out.
    pub(crate) fn has_expired(&self) -> bool {
        self.shown.borrow().iter().any(|s| s.expired)
    }

    /// Readies the announcements for a build: takes out the shown ones whose time is over
    /// (returned, for the caller to drop once the build is made, which wipes them), and moves
    /// the waiting ones to the shown, each with a node id from `fresh` and a timer owned by
    /// `scope`. Inside the runtime.
    pub(crate) fn hand_over(
        &self,
        scope: Scope,
        mut fresh: impl FnMut() -> NodeId,
    ) -> VecDeque<Shown> {
        let (gone, kept) = std::mem::take(&mut *self.shown.borrow_mut())
            .into_iter()
            .partition(|s| s.expired);
        *self.shown.borrow_mut() = kept;
        let pending = std::mem::take(&mut *self.pending.borrow_mut());
        for announcement in pending {
            let id = fresh();
            // Outside a frame, so it counts from the next frame's time: never early. Owned by
            // the app's scope, not by the handler that announced. Its only effect is the change
            // at its deadline, so it gets no frame lead: a frame before it would draw nothing.
            let timer = scope.run(|| {
                after_without_lead(u32::from(ANNOUNCE_KEEP_MS), move || announcer().expire(id))
            });
            self.shown.borrow_mut().push_back(Shown {
                announcement,
                id,
                timer,
                expired: false,
            });
        }
        gone
    }

    /// The shown announcements' nodes, oldest first, as `(id, text, urgency)`.
    pub(crate) fn with_shown<R>(
        &self,
        f: impl FnOnce(&mut dyn Iterator<Item = (NodeId, &str, Urgency)>) -> R,
    ) -> R {
        let shown = self.shown.borrow();
        let mut items = shown
            .iter()
            .map(|s| (s.id, s.announcement.text.as_str(), s.announcement.urgency));
        f(&mut items)
    }

    /// `id`'s time is over (its timer fired).
    fn expire(&self, id: NodeId) {
        if let Some(s) = self.shown.borrow_mut().iter_mut().find(|s| s.id == id) {
            s.expired = true;
        }
    }
}

/// Asks screen readers to speak `text`. Does nothing while no accessibility service is active.
///
/// Nothing is kept while the app is in the background either
/// ([`App::set_foreground`](crate::App::set_foreground)): nothing can be spoken from there, so
/// a message announced then (by a plugin reply, an effect reacting to the app leaving) is
/// dropped and wiped at once, and nothing stale is spoken on return.
///
/// Callable wherever the runtime is current: a handler, an effect, a timer, a plugin reply
/// callback. The message goes out with the next accessibility update, which the platform sends
/// at once (see [`AccessibilityChange::Urgent`](crate::AccessibilityChange::Urgent)), and its
/// node stays in the tree for about a second so the screen reader can read it. At most 4 are
/// kept, waiting or shown; past that the oldest goes. A text longer than 1,000 characters is
/// cut there. An empty text says nothing and is dropped.
///
/// The text is never logged. The copy kept here is wiped when its node leaves the tree handed
/// to the platform (about a second plus one of the platform's intervals after it went out), or
/// at once when it is dropped: a burst past 4, accessibility turned off, the lock path
/// ([`App::wipe_sensitive`](crate::App::wipe_sensitive)) or memory pressure
/// ([`App::clear_text_caches`](crate::App::clear_text_caches)), the app going to the
/// background, the app gone. Announce nothing secret all the same: the screen reader speaks it
/// aloud.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter), like the other runtime functions.
pub fn announce(text: impl Into<String>, urgency: Urgency) {
    // Made first, so a text dropped unkept is wiped too.
    let announcement = Announcement::new(text.into(), urgency);
    announcer().push(announcement);
}

/// The runtime's announcer.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub(crate) fn announcer() -> Rc<Announcer> {
    extension::<Announcer>()
}

#[cfg(test)]
mod tests;
