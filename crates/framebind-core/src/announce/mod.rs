//! Messages that a screen reader speaks without the user moving to anything ([`announce`]).
//!
//! An announcement is a node of its own in the accessibility tree: a [`Live`](accesskit::Live)
//! label under the window root. The next tree build
//! ([`App::accessibility_tree`](crate::App::accessibility_tree)) adds it with an id never used
//! before, so the same text is spoken again when it is announced twice. The node then stays for
//! [`ANNOUNCE_KEEP_MS`], because a screen reader fetches it only after the event reaches it.
//!
//! Each text is wiped when its node leaves the tree or when it is dropped before that.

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
    /// Spoken when the reader has finished what it is saying. For "Copied" or "Saved".
    Polite,
    /// Spoken at once, interrupting the reader. For an error that blocks the user.
    Assertive,
}

/// The most announcements kept, waiting and shown together. Past it the oldest shown one goes
/// first, then the oldest waiting one.
pub(crate) const MAX_ANNOUNCEMENTS: usize = 4;

/// The longest text kept, in `char`s.
pub(crate) const MAX_ANNOUNCE_CHARS: usize = 1_000;

/// How long an announcement stays in the tree, counted from the first frame after the build that
/// added it.
pub(crate) const ANNOUNCE_KEEP_MS: u16 = 1_000;

/// Wipes its text when dropped.
pub(crate) struct Announcement {
    text: String,
    urgency: Urgency,
}

impl Announcement {
    /// Cuts `text` to [`MAX_ANNOUNCE_CHARS`] and wipes a text that was too long.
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
    /// Prints the length and not the text.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Announcement")
            .field("urgency", &self.urgency)
            .field("len", &self.text.len())
            .finish()
    }
}

/// An announcement that is in the tree.
#[derive(Debug)]
pub(crate) struct Shown {
    announcement: Announcement,
    id: NodeId,
    timer: Timer,
    /// The timer fired, and the next build leaves the node out.
    expired: bool,
}

/// The runtime's announcements, for the UI thread.
#[derive(Default, Debug)]
pub(crate) struct Announcer {
    /// Whether an accessibility service is active. Nothing is kept while none is.
    active: Cell<bool>,
    /// Nothing is kept in the background, where no timer would remove it.
    background: Cell<bool>,
    /// Announced since the last build, oldest first.
    pending: RefCell<VecDeque<Announcement>>,
    /// In the tree, oldest first.
    shown: RefCell<VecDeque<Shown>>,
}

impl Announcer {
    /// Keeps `announcement` for the next build, or drops it when nobody would hear it. Must run
    /// inside the runtime.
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

    /// Must run inside the runtime.
    pub(crate) fn set_active(&self, active: bool) {
        self.active.set(active);
        if !active {
            self.clear();
        }
    }

    /// In the background nothing new is kept. The caller clears what is.
    pub(crate) fn set_foreground(&self, foreground: bool) {
        self.background.set(!foreground);
    }

    /// Drops every announcement and its timer. True when the tree changes. Must run inside the
    /// runtime.
    pub(crate) fn clear(&self) -> bool {
        // Taken out first, so that nothing is borrowed during the cancels and drops.
        drop(std::mem::take(&mut *self.pending.borrow_mut()));
        let shown = std::mem::take(&mut *self.shown.borrow_mut());
        let any = !shown.is_empty();
        for s in shown {
            s.timer.cancel();
        }
        any
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.pending.borrow().is_empty()
    }

    pub(crate) fn pending_len(&self) -> usize {
        self.pending.borrow().len()
    }

    /// Whether the next build leaves a shown announcement out.
    pub(crate) fn has_expired(&self) -> bool {
        self.shown.borrow().iter().any(|s| s.expired)
    }

    /// Moves the waiting announcements into the tree, with ids from `fresh` and timers owned by
    /// `scope`, and returns the expired ones. The caller drops those after the build. Must run
    /// inside the runtime.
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
            // The build runs outside a frame, so the timer counts from the next one. It asks for no
            // frame ahead of its deadline, because that frame would draw nothing.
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

    /// Calls `f` with the shown announcements, oldest first.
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

    fn expire(&self, id: NodeId) {
        if let Some(s) = self.shown.borrow_mut().iter_mut().find(|s| s.id == id) {
            s.expired = true;
        }
    }
}

/// Asks screen readers to speak `text`. Does nothing while no accessibility service is active or
/// the app is in the background.
///
/// The message goes out with the next accessibility update, which the platform sends at once (see
/// [`AccessibilityChange::Urgent`](crate::AccessibilityChange::Urgent)). At most 4 messages are
/// kept, and the oldest goes first. A text is cut at 1,000 characters.
///
/// The text is never logged, and the copy kept here is wiped after about a second. Still, announce
/// nothing secret: the screen reader speaks it aloud.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn announce(text: impl Into<String>, urgency: Urgency) {
    // Made first, so that a text that is not kept is wiped too.
    let announcement = Announcement::new(text.into(), urgency);
    announcer().push(announcement);
}

/// The runtime's announcer. Panics outside [`Runtime::enter`](crate::Runtime::enter).
pub(crate) fn announcer() -> Rc<Announcer> {
    extension::<Announcer>()
}

#[cfg(test)]
mod tests;
