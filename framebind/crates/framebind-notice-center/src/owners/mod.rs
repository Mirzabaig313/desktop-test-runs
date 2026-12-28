//! Whose notification it is that the center's one delegate is asked about.
//!
//! The center has one delegate for the app, so each plugin that posts registers its names with an
//! owner, and the delegate asks the owner of the notification's name. A notification with no owner
//! gets the answer it has with no delegate. The names of two prefixes never meet ([`Names`]), so
//! the order in which they register changes nothing.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use std::{fmt, process};

use crate::background::Background;
use crate::guard::guarded;
use crate::names::Names;
use crate::notices::{Kind, NoticeId, Posts, presentation};

#[cfg(test)]
mod tests;

/// The most plugins of one app that post notifications.
pub const MAX_NOTICE_OWNERS: usize = 4;

const OTHER_COUNT: &str = "a plugin registers one number of names";

/// A plugin's answers about its own notifications. Each method runs on whatever thread the system
/// calls the delegate on, often the main one, and the system waits for it: it returns at once. A
/// panic in one counts as no answer.
pub trait NoticeOwner: Send + Sync {
    /// How `arrival` shows, which arrives while the app is in front. Not asked for one that the
    /// plugin removed since it was posted, which shows nothing.
    fn present(&self, arrival: Arrival) -> Presentation;

    /// The same for one that an earlier run of the app posted or scheduled, and that this run did
    /// not remove. Not at all, unless the owner says otherwise: what an earlier run showed can be
    /// out of date, while what it scheduled comes at the time it was meant for.
    fn present_left(&self, arrival: Arrival) -> Presentation {
        let _ = arrival;
        Presentation::Nothing
    }

    /// Whether the plugin posts with a sound ([`Notice::has_sound`](crate::Notice::has_sound)), so
    /// that the user is asked for that too. The system asks once for the whole app, so the question
    /// of any plugin asks for what all of them need.
    fn plays_sound(&self) -> bool {
        false
    }

    /// The user tapped a notification that this run of the app or an earlier one posted. The app is
    /// in front, or comes there.
    fn tapped(&self, tap: Tap);
}

/// A tap on a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Tap {
    /// The notification's slot.
    pub slot: usize,
    /// The number it was posted with ([`Notice::place`](crate::Notice::place)); `None` when it has
    /// none, or something that is no such number.
    pub place: Option<u32>,
}

/// A notification that arrives while the app is in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Arrival {
    /// Its slot.
    pub slot: usize,
    /// Whether it was posted as one that raises a banner.
    pub raises_banner: bool,
}

/// How a notification shows while the app is in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Presentation {
    /// Not at all.
    Nothing,
    /// In the list alone.
    List,
    /// In the list, and as a banner.
    ListAndBanner,
}

/// Why a plugin's names were not registered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RegisterError {
    /// The app has [`MAX_NOTICE_OWNERS`] plugins that post already.
    TooManyOwners,
}

impl fmt::Display for RegisterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RegisterError::TooManyOwners => "too many plugins post notifications in this app",
        })
    }
}

impl std::error::Error for RegisterError {}

/// One of the app's notifications, as the delegate and the list hand it over. What it says is read
/// once its name is known.
pub(crate) trait Delivered {
    fn is_named(&self, name: &str) -> bool;
    /// The number that a post of this crate's put under `key`, `None` for anything else there.
    fn number(&self, key: &str) -> Option<u64>;
    /// Whether it was posted at the level that raises a banner.
    fn is_active(&self) -> bool;
    /// Whether it was posted for a later time.
    fn is_scheduled(&self) -> bool;
    /// That time, when it waits for it and has it under `key`.
    fn due(&self, key: &str) -> Option<Instant>;
}

/// Which of the notifications of `names` this is; `None` for any other of the app's. One with no
/// numbers that read as ones has the run 0 and the number 0, which no post has.
pub(crate) fn notice_id(names: &Names, notice: &impl Delivered) -> Option<NoticeId> {
    let slot = names.slot(|name| notice.is_named(name))?;
    Some(NoticeId {
        slot,
        run: notice.number(&names.run_key()).unwrap_or(0),
        number: notice.number(&names.number_key()).unwrap_or(0),
        kind: if notice.is_scheduled() {
            Kind::Scheduled
        } else {
            Kind::Shown
        },
        due: notice.due(&names.due_key()),
    })
}

/// The plugins of one app that post, and the posts of each.
pub(crate) struct Owners {
    run: OnceLock<u64>,
    /// At most [`MAX_NOTICE_OWNERS`].
    claims: Mutex<Vec<Claim>>,
    background: Background,
}

#[derive(Clone)]
struct Claim {
    names: Names,
    /// Every half of the plugin in this process posts under the same names, so they share these.
    posts: Arc<Posts>,
    /// The owners of its halves that are not closed, the newest last. The halves keep them.
    owners: Vec<Weak<dyn NoticeOwner>>,
}

impl Claim {
    /// The owner that answers: the newest half's.
    fn owner(&self) -> Option<Arc<dyn NoticeOwner>> {
        self.owners.iter().rev().find_map(Weak::upgrade)
    }
}

/// One half's place among the owners. It keeps the half's owner.
pub(crate) struct Registration {
    names: Names,
    owner: Arc<dyn NoticeOwner>,
}

impl Owners {
    pub(crate) const fn new() -> Owners {
        Owners {
            run: OnceLock::new(),
            claims: Mutex::new(Vec::new()),
            background: Background::new(),
        }
    }

    /// Those of a run of the app with this number, for a test's center.
    pub(crate) fn of_run(run: u64) -> Owners {
        Owners {
            run: OnceLock::from(run),
            claims: Mutex::new(Vec::new()),
            background: Background::new(),
        }
    }

    /// The app's time in the background, which the calls of all plugins share.
    pub(crate) fn background(&self) -> &Background {
        &self.background
    }

    /// No code of anyone else's runs under the lock, so a poisoned one is whole.
    fn lock(&self) -> MutexGuard<'_, Vec<Claim>> {
        self.claims.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has `owner` answer for `names` until its half closes, and gives the posts under them. A
    /// second half of one plugin answers in the place of the first while it is there, and has the
    /// same posts.
    ///
    /// # Panics
    ///
    /// When the prefix of `names` is registered with another number of names.
    pub(crate) fn register(
        &self,
        names: Names,
        owner: Arc<dyn NoticeOwner>,
    ) -> Result<(Arc<Posts>, Registration), RegisterError> {
        let run = *self.run.get_or_init(run_number);
        let mut claims = self.lock();
        let known = claims
            .iter()
            .position(|claim| claim.names.prefix() == names.prefix());
        let at = match known {
            Some(at) => at,
            None if claims.len() == MAX_NOTICE_OWNERS => return Err(RegisterError::TooManyOwners),
            None => {
                claims.push(Claim {
                    names,
                    posts: Arc::new(Posts::new(run, names.count())),
                    owners: Vec::new(),
                });
                claims.len() - 1
            }
        };
        let claim = &mut claims[at];
        if claim.names != names {
            drop(claims);
            panic!("{OTHER_COUNT}");
        }
        // The owners of halves that were dropped unclosed go here, so there is one for each half.
        claim.owners.retain(|owner| owner.strong_count() > 0);
        claim.owners.push(Arc::downgrade(&owner));
        Ok((Arc::clone(&claim.posts), Registration { names, owner }))
    }

    /// The half of `registration` closed: its owner is asked no more, and the half before it
    /// answers again.
    pub(crate) fn withdraw(&self, registration: &Registration) {
        let closed = Arc::downgrade(&registration.owner);
        let mut claims = self.lock();
        for claim in claims.iter_mut().filter(|c| c.names == registration.names) {
            let at = claim.owners.iter().rposition(|owner| owner.ptr_eq(&closed));
            if let Some(at) = at {
                claim.owners.remove(at);
            }
        }
    }

    /// The claim that `notice` falls under, and which notification it is.
    fn find(&self, notice: &impl Delivered) -> Option<(Claim, NoticeId)> {
        // The system is asked about each name with no lock held.
        let claims = self.lock().clone();
        claims
            .into_iter()
            .find_map(|claim| notice_id(&claim.names, notice).map(|id| (claim, id)))
    }

    /// Whether a plugin that is not closed plays a sound.
    pub(crate) fn any_plays_sound(&self) -> bool {
        // Asked with no lock held.
        let claims = self.lock().clone();
        let mut owners = claims.iter().filter_map(Claim::owner);
        owners.any(|owner| guarded(|| owner.plays_sound()).unwrap_or(false))
    }

    /// How `notice` shows, which arrives while the app is in front: not at all with no owner, as
    /// with no delegate, and when anything here fails.
    pub(crate) fn presentation_of(&self, notice: &impl Delivered) -> Presentation {
        let shown = guarded(|| {
            let (claim, id) = self.find(notice)?;
            let arrival = Arrival {
                slot: id.slot,
                raises_banner: notice.is_active(),
            };
            // Asked again after the answer: the plugin can have ended it while its owner answered.
            if claim.posts.is_left(id) {
                let shown = claim.owner()?.present_left(arrival);
                return claim.posts.is_left(id).then_some(shown);
            }
            if claim.posts.is_over(id) {
                claim.posts.refused(id);
                return None;
            }
            let shown = claim.owner()?.present(arrival);
            Some(presentation(&claim.posts, Some(id), shown))
        });
        shown.flatten().unwrap_or(Presentation::Nothing)
    }

    /// Tells the owner of `notice` that the user tapped it. Nobody hears of one with no owner, nor
    /// of one whose halves are all closed.
    pub(crate) fn tapped(&self, notice: &impl Delivered) {
        guarded(|| {
            let (claim, id) = self.find(notice)?;
            let place = notice.number(&claim.names.place_key());
            claim.owner()?.tapped(Tap {
                slot: id.slot,
                place: place.and_then(|place| u32::try_from(place).ok()),
            });
            Some(())
        });
    }
}

/// A number for this run of the app: the time it is first asked for, in ms since 1970, and the
/// process id in the low 20 bits. A run before this one, and a second instance beside it, have
/// another. It fits a signed number, as Foundation reads it.
fn run_number() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let millis = now.map_or(0, |now| u64::try_from(now.as_millis()).unwrap_or(0));
    ((millis << 20) | u64::from(process::id() & 0xf_ffff)) & (u64::MAX >> 1)
}

/// Who answers for the app's notification center.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DelegateHolder {
    /// No delegate is set.
    Nobody,
    /// This crate.
    Ours,
    /// The app.
    App,
}

/// The center's place for its delegate, on the main thread.
pub(crate) trait DelegatePlace {
    fn holder(&self) -> DelegateHolder;
    fn set_ours(&self);
}

/// Has this crate answer for the center when nobody does. An app's own delegate stays. Whether this
/// crate answers now.
pub(crate) fn claim_delegate(place: &impl DelegatePlace) -> bool {
    if place.holder() == DelegateHolder::Nobody {
        place.set_ours();
    }
    place.holder() == DelegateHolder::Ours
}
