//! The random orders over three kinds of system, and that the check can fail.

use std::sync::Condvar;

use super::*;
use crate::platform::testing::{LateEnd, TestSystem, check_random_orders, late_post};

/// How a system answers a removal, and whether one can overtake a post.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Everything is over when it is answered, but for a post that its surface gave up on.
    Prompt,
    /// It says only that it was asked, and a removal can overtake a post.
    OnlyAsks,
    /// It says that it is done, and a removal can overtake a post all the same.
    Overtakes,
}

/// How long a post is on its way at most.
const ON_ITS_WAY_MS: u32 = 900;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trouble {
    Fails,
    Panics,
    /// It answers, and is carried out later.
    IsLate,
    /// It fails with its `LatePost` kept, and lands later.
    GivesUp,
    /// It does not return until the system recovers.
    Hangs,
    IsOff,
}

struct OnItsWay {
    id: NotificationId,
    is_show: bool,
    title: String,
    /// `None` for as long as its surface has said nothing of it.
    left_ms: Option<u32>,
    late: Option<LatePost>,
}

#[derive(Default)]
struct Things {
    /// Id, title, and for a scheduled one whether its time can come.
    shown: Vec<(NotificationId, String)>,
    scheduled: Vec<(NotificationId, String, bool)>,
    on_their_way: Vec<OnItsWay>,
    post: Option<Trouble>,
    remove_shown: Option<Trouble>,
    remove_scheduled: Option<Trouble>,
    is_stuck: bool,
}

struct Model {
    kind: Kind,
    things: Mutex<Things>,
    recovered: Condvar,
}

impl Model {
    fn new(kind: Kind) -> Arc<Model> {
        Arc::new(Model {
            kind,
            things: Mutex::default(),
            recovered: Condvar::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Things> {
        self.things.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next trouble of the kind that `of` names. A hang counts from here on: a recovery between the
    /// two would be missed, and the method would hang for good.
    fn take_trouble(&self, of: fn(&mut Things) -> &mut Option<Trouble>) -> Option<Trouble> {
        let mut things = self.lock();
        let trouble = of(&mut things).take();
        things.is_stuck |= trouble == Some(Trouble::Hangs);
        trouble
    }

    fn hang(&self) {
        let waited = self
            .recovered
            .wait_timeout_while(self.lock(), HANG_GUARD, |things| things.is_stuck);
        drop(waited);
    }

    fn land(&self, is_over: impl Fn(&OnItsWay) -> bool) {
        let mut things = self.lock();
        let landed: Vec<OnItsWay> = things.on_their_way.extract_if(.., |p| is_over(p)).collect();
        for post in &landed {
            things.put(post.id, post.is_show, &post.title, false);
        }
        drop(things);
        for late in landed.into_iter().filter_map(|post| post.late) {
            late.landed();
        }
    }

    fn post(
        &self,
        id: NotificationId,
        is_show: bool,
        notification: &PostedNotification<'_>,
        late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        let mut things = self.lock();
        let trouble = things.post.take();
        let title = notification.title.to_owned();
        // What is on its way under the id lands first, and is replaced at once.
        things
            .on_their_way
            .retain(|post| post.id != id || post.is_show != is_show);
        let mut on_its_way = OnItsWay {
            id,
            is_show,
            title,
            left_ms: Some(ON_ITS_WAY_MS),
            late: None,
        };
        match trouble {
            Some(Trouble::Fails) if self.kind != Kind::Prompt => {
                things.on_their_way.push(on_its_way);
                return Err(SurfaceError::Failed);
            }
            Some(Trouble::Fails) => return Err(SurfaceError::Failed),
            Some(Trouble::IsOff) => return Ok(PostAnswer::NotificationsOff),
            Some(Trouble::IsLate) if self.kind != Kind::Prompt => {
                things.on_their_way.push(on_its_way);
                return Ok(PostAnswer::Taken);
            }
            Some(Trouble::GivesUp) => {
                on_its_way.left_ms = None;
                on_its_way.late = Some(late);
                things.on_their_way.push(on_its_way);
                return Err(SurfaceError::Failed);
            }
            Some(Trouble::Hangs) => {
                things.is_stuck = true;
                drop(things);
                // Only the call holds the id.
                drop(late);
                self.hang();
                things = self.lock();
            }
            _ => {}
        }
        things.put(id, is_show, &on_its_way.title, true);
        drop(things);
        assert!(trouble != Some(Trouble::Panics), "the model panics");
        Ok(PostAnswer::Taken)
    }

    fn begin_removal(&self, trouble: Option<Trouble>) -> Result<(), SurfaceError> {
        match trouble {
            Some(Trouble::Hangs) => {
                self.hang();
                Err(SurfaceError::Failed)
            }
            Some(Trouble::Panics) => panic!("the model panics"),
            Some(_) => Err(SurfaceError::Failed),
            None => Ok(()),
        }
    }
}

impl Things {
    fn put(&mut self, id: NotificationId, is_show: bool, title: &str, is_in_order: bool) {
        let title = title.to_owned();
        if is_show {
            self.shown.retain(|(shown, _)| *shown != id);
            self.shown.push((id, title));
        } else {
            self.scheduled.retain(|(scheduled, ..)| *scheduled != id);
            self.scheduled.push((id, title, is_in_order));
        }
    }
}

impl TestSystem for Model {
    type Surface = Handle;

    fn surface(self: &Arc<Self>, _: TapSink) -> Handle {
        Handle(Arc::clone(self))
    }

    fn on_screen(&self) -> Vec<(NotificationId, String)> {
        self.lock().shown.clone()
    }

    fn scheduled(&self) -> Vec<(NotificationId, String)> {
        let things = self.lock();
        let scheduled = things.scheduled.iter();
        scheduled
            .map(|(id, title, _)| (*id, title.clone()))
            .collect()
    }

    fn disturb(&self, choice: u32) {
        let mut things = self.lock();
        let of_post = [
            Trouble::Fails,
            Trouble::Panics,
            Trouble::IsLate,
            Trouble::GivesUp,
            Trouble::Hangs,
            Trouble::IsOff,
        ];
        let of_removal = [Trouble::Fails, Trouble::Panics, Trouble::Hangs];
        let kind = choice / 8;
        match choice % 8 {
            0..4 => things.post = Some(of_post[(kind % 6) as usize]),
            4 | 5 => things.remove_shown = Some(of_removal[(kind % 3) as usize]),
            6 => things.remove_scheduled = Some(of_removal[(kind % 3) as usize]),
            _ if kind % 2 == 0 => {
                drop(things);
                self.land(|post| post.late.is_some());
            }
            _ => {
                let at = things.scheduled.iter().position(|(.., can_come)| *can_come);
                if let Some(at) = at {
                    let (id, title, _) = things.scheduled.remove(at);
                    // A show that came before it is on screen by then.
                    things
                        .on_their_way
                        .retain(|post| post.id != id || !post.is_show || post.late.is_some());
                    things.put(id, true, &title, true);
                }
            }
        }
    }

    fn pass_time(&self, millis: u32) {
        for post in &mut self.lock().on_their_way {
            post.left_ms = post.left_ms.map(|left| left.saturating_sub(millis));
        }
        self.land(|post| post.left_ms == Some(0));
    }

    fn is_hanging(&self) -> Option<bool> {
        Some(self.lock().is_stuck)
    }

    fn recover(&self) {
        let mut things = self.lock();
        things.post = None;
        things.remove_shown = None;
        things.remove_scheduled = None;
        things.is_stuck = false;
        drop(things);
        self.recovered.notify_all();
        self.land(|_| true);
    }
}

struct Handle(Arc<Model>);

impl NoticeSurface for Handle {
    fn abilities(&self) -> SystemAbilities {
        SystemAbilities {
            schedules_while_closed: true,
            ..SystemAbilities::none()
        }
    }

    fn access(&self) -> Result<PermissionState, SurfaceError> {
        Ok(PermissionState::Granted)
    }

    fn show(
        &self,
        id: NotificationId,
        notification: &PostedNotification<'_>,
        late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        self.0.post(id, true, notification, late)
    }

    fn schedule(
        &self,
        id: NotificationId,
        _: u32,
        notification: &PostedNotification<'_>,
        late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        self.0.post(id, false, notification, late)
    }

    fn remove_shown(&self, ids: &[NotificationId]) -> Result<Removal, SurfaceError> {
        let trouble = self.0.take_trouble(|things| &mut things.remove_shown);
        self.0.begin_removal(trouble)?;
        self.0.lock().shown.retain(|(id, _)| !ids.contains(id));
        Ok(match self.0.kind {
            Kind::OnlyAsks => Removal::Asked,
            Kind::Prompt | Kind::Overtakes => Removal::Done,
        })
    }

    fn remove_scheduled(&self, ids: &[NotificationId]) -> Result<(), SurfaceError> {
        let trouble = self.0.take_trouble(|things| &mut things.remove_scheduled);
        self.0.begin_removal(trouble)?;
        let is_kept = |(id, ..): &(NotificationId, String, bool)| !ids.contains(id);
        self.0.lock().scheduled.retain(is_kept);
        Ok(())
    }
}

/// For a longer look: `FRAMEBIND_NOTICE_ORDERS=2000`.
fn orders() -> u32 {
    let asked = std::env::var("FRAMEBIND_NOTICE_ORDERS").ok();
    asked.and_then(|asked| asked.parse().ok()).unwrap_or(150)
}

#[test]
fn a_prompt_system_keeps_nothing_old() {
    check_random_orders(|| Model::new(Kind::Prompt), orders());
}

#[test]
fn a_system_that_only_asks_keeps_nothing_old() {
    check_random_orders(|| Model::new(Kind::OnlyAsks), orders());
}

#[test]
fn a_system_that_overtakes_keeps_nothing_old() {
    check_random_orders(|| Model::new(Kind::Overtakes), orders());
}

#[test]
fn a_late_post_of_a_tests_own_tells_its_end() {
    let (late, ends) = late_post();
    late.landed();
    let told: Vec<LateEnd> = ends.try_iter().collect();
    assert_eq!(told, [LateEnd::Landed, LateEnd::Dropped]);
    let (late, ends) = late_post();
    drop(late);
    assert_eq!(ends.try_iter().collect::<Vec<_>>(), [LateEnd::Dropped]);
}
