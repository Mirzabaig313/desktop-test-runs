//! Finds the plugin that a notification belongs to, for the center's one delegate.
//!
//! Each plugin registers its names with an owner. A notification without an owner is handled as if
//! there were no delegate.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use std::{fmt, process};

use crate::background::Background;
use crate::guard::guarded;
use crate::names::Names;
use crate::notices::{Kind, NoticeId, Posts, presentation};

#[cfg(test)]
mod tests;

/// The most plugins of one app that can post notifications.
pub const MAX_NOTICE_OWNERS: usize = 4;

const OTHER_COUNT: &str = "a plugin registers one number of names";

/// A plugin's answers about its own notifications. The system waits for each method, often on the
/// main thread, so return at once. A panic counts as no answer.
pub trait NoticeOwner: Send + Sync {
    /// How a notification that arrives while the app is in front shows. Not called for one that the
    /// plugin has removed.
    fn present(&self, arrival: Arrival) -> Presentation;

    /// [`present`](NoticeOwner::present) for a notification that an earlier run of the app posted
    /// or scheduled and this run has not removed. It does not show by default, since its content
    /// can be out of date.
    fn present_left(&self, arrival: Arrival) -> Presentation {
        let _ = arrival;
        Presentation::Nothing
    }

    /// Whether the plugin posts with a sound ([`Notice::has_sound`](crate::Notice::has_sound)). The
    /// system asks the user once for the whole app, so any plugin's question covers what all of
    /// them need.
    fn plays_sound(&self) -> bool {
        false
    }

    /// The user tapped a notification of this run or an earlier one. The app is in front, or about
    /// to be.
    fn tapped(&self, tap: Tap);
}

/// A tap on a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Tap {
    /// The notification's slot.
    pub slot: usize,
    /// The number it was posted with ([`Notice::place`](crate::Notice::place)). `None` if it has
    /// none, or something else in its place.
    pub place: Option<u32>,
}

/// A notification that arrives while the app is in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Arrival {
    /// The notification's slot.
    pub slot: usize,
    /// Whether it was posted to raise a banner.
    pub raises_banner: bool,
}

/// How a notification shows while the app is in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Presentation {
    /// Not at all.
    Nothing,
    /// In the list only.
    List,
    /// In the list, and as a banner.
    ListAndBanner,
}

/// Why a plugin's names were not registered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RegisterError {
    /// The app already has [`MAX_NOTICE_OWNERS`] plugins that post.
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

pub(crate) trait Delivered {
    fn is_named(&self, name: &str) -> bool;
    /// The number that this crate stored under `key`. `None` for anything else.
    fn number(&self, key: &str) -> Option<u64>;
    fn is_active(&self) -> bool;
    fn is_scheduled(&self) -> bool;
    /// When it is due, stored under `key`.
    fn due(&self, key: &str) -> Option<Instant>;
}

/// Which notification of `names` this is. `None` for any other. Without readable numbers it has run
/// 0 and number 0, which no post has.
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

pub(crate) struct Owners {
    run: OnceLock<u64>,
    /// At most [`MAX_NOTICE_OWNERS`].
    claims: Mutex<Vec<Claim>>,
    background: Background,
}

#[derive(Clone)]
struct Claim {
    names: Names,
    /// Shared by all halves of the plugin, which post under the same names.
    posts: Arc<Posts>,
    /// The owners of the halves that are not closed, the newest last. The halves keep them alive.
    owners: Vec<Weak<dyn NoticeOwner>>,
}

impl Claim {
    /// The newest half's owner answers.
    fn owner(&self) -> Option<Arc<dyn NoticeOwner>> {
        self.owners.iter().rev().find_map(Weak::upgrade)
    }
}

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

    pub(crate) fn of_run(run: u64) -> Owners {
        Owners {
            run: OnceLock::from(run),
            claims: Mutex::new(Vec::new()),
            background: Background::new(),
        }
    }

    pub(crate) fn background(&self) -> &Background {
        &self.background
    }

    /// A poisoned lock is safe to use: no foreign code runs under it.
    fn lock(&self) -> MutexGuard<'_, Vec<Claim>> {
        self.claims.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Registers `owner` for `names` until its half closes, and returns the plugin's posts. A
    /// second half of one plugin shares the posts and answers in place of the first.
    ///
    /// # Panics
    ///
    /// If the prefix of `names` is registered with another number of names.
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
        // Drops the owners of halves that were dropped without being closed.
        claim.owners.retain(|owner| owner.strong_count() > 0);
        claim.owners.push(Arc::downgrade(&owner));
        Ok((Arc::clone(&claim.posts), Registration { names, owner }))
    }

    /// Removes a closed half's owner. The half before it answers again.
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

    fn find(&self, notice: &impl Delivered) -> Option<(Claim, NoticeId)> {
        // The system is asked about each name without the lock.
        let claims = self.lock().clone();
        claims
            .into_iter()
            .find_map(|claim| notice_id(&claim.names, notice).map(|id| (claim, id)))
    }

    pub(crate) fn any_plays_sound(&self) -> bool {
        // Asked without the lock.
        let claims = self.lock().clone();
        let mut owners = claims.iter().filter_map(Claim::owner);
        owners.any(|owner| guarded(|| owner.plays_sound()).unwrap_or(false))
    }

    pub(crate) fn presentation_of(&self, notice: &impl Delivered) -> Presentation {
        let shown = guarded(|| {
            let (claim, id) = self.find(notice)?;
            let arrival = Arrival {
                slot: id.slot,
                raises_banner: notice.is_active(),
            };
            // Checked again after the answer: the plugin can have ended it meanwhile.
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

    /// Tells the owner of `notice` that the user tapped it, if a half is still open.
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

/// Identifies this run of the app: the time in ms since 1970, with the process id in the low 20
/// bits. The top bit is clear, since Foundation reads a signed number.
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

pub(crate) trait DelegatePlace {
    fn holder(&self) -> DelegateHolder;
    fn set_ours(&self);
}

/// Sets this crate's delegate if there is none. Returns whether it is in place.
pub(crate) fn claim_delegate(place: &impl DelegatePlace) -> bool {
    if place.holder() == DelegateHolder::Nobody {
        place.set_ours();
    }
    place.holder() == DelegateHolder::Ours
}
