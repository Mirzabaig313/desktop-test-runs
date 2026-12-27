//! The engine over a fake screen and a fake clock, run by the driver as a host runs a half.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_core::plugin::{HALF_FAILED_CODE, HalfCall, HalfReply, PlatformHalf, PluginError};
use framebind_test::plugin::half::{CallTicket, HalfDriver};

use super::{
    LatePost, LiveSurface, LiveUpdateEngine, OnAccess, Outcome, PostedContent, Removal, SHOW,
    ShowReply,
};
use crate::tests::vectors::owned;
use crate::{Access, LiveContent, MAX_LIVE_UPDATES, Promotion, PromotionAccess, wire};

mod calls;
mod close;
mod late;
mod order;
mod orders;
mod removals;
mod slots;
mod stale;

/// A hang guard only.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// What a test plans for one call of a method: where it says that it came, and what it waits for.
type Gate = (Sender<()>, Receiver<()>);

/// A platform whose screen holds what was posted and not removed.
#[derive(Default)]
pub(crate) struct FakeScreen {
    state: Mutex<Screen>,
}

#[derive(Default)]
struct Screen {
    hides: bool,
    /// What each slot shows.
    shown: [Option<LiveContent>; MAX_LIVE_UPDATES],
    /// Every post that landed, with its slot.
    posts: Vec<(usize, LiveContent)>,
    /// Every removal that was asked for: a slot, or `None` for all.
    ends: Vec<Option<usize>>,
    /// Every other method that was called.
    others: usize,
    /// The next show's answer in place of "shown"; it posts nothing.
    answer: Option<Result<ShowReply, PluginError>>,
    /// The next show gives up, and its post waits here with what it posts.
    keeps_late: bool,
    /// That post lands before the show returns.
    lands_at_once: bool,
    late: Option<(usize, LiveContent, LatePost)>,
    /// How many of the next removals fail.
    failing_ends: usize,
    /// What a failing removal answers in place of the usual failure.
    end_error: Option<PluginError>,
    /// How many of the next removals are only asked for, and overtake the post they are for.
    overtaking_ends: usize,
    panics: bool,
    /// The next show posts, and then panics.
    panics_after_post: bool,
    /// The system removes no stale post, so the engine does.
    leaves_stale_posts: bool,
    /// What each show was told: whether it is its live update's first.
    firsts: Vec<bool>,
    show_gate: Option<Gate>,
    end_gate: Option<Gate>,
    on_access: Option<OnAccess>,
}

const FAILED: i32 = 7;

fn failure() -> PluginError {
    PluginError::Plugin {
        code: FAILED,
        message: "the fake failed".to_owned(),
    }
}

fn granted() -> Access {
    Access::new(true, PromotionAccess::Unsupported, 0)
}

const SHOWN: ShowReply = ShowReply {
    outcome: Outcome::Shown,
    promotion: Promotion::Unsupported,
};

fn reply(outcome: Outcome) -> ShowReply {
    ShowReply {
        outcome,
        promotion: Promotion::Unsupported,
    }
}

fn pass(gate: Option<Gate>) {
    if let Some((came, go)) = gate {
        let _ = came.send(());
        let _ = go.recv_timeout(HANG_GUARD);
    }
}

fn gate() -> (Gate, Receiver<()>, Sender<()>) {
    let (came_to, came) = mpsc::channel();
    let (go, go_from) = mpsc::channel();
    ((came_to, go_from), came, go)
}

impl FakeScreen {
    pub(crate) fn new() -> Arc<FakeScreen> {
        Arc::default()
    }

    /// One that keeps a hidden live update off the lock screen, so it gets every content whole.
    pub(crate) fn hiding() -> Arc<FakeScreen> {
        let screen = FakeScreen::new();
        screen.lock().hides = true;
        screen
    }

    fn lock(&self) -> MutexGuard<'_, Screen> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn posts(&self) -> Vec<(usize, LiveContent)> {
        self.lock().posts.clone()
    }

    pub(crate) fn is_untouched(&self) -> bool {
        let screen = self.lock();
        screen.posts.is_empty() && screen.ends.is_empty() && screen.others == 0
    }

    /// The user grants what a permission question asked, if there was one.
    pub(crate) fn answer_the_question(&self) {
        let on_access = self.lock().on_access.take();
        if let Some(on_access) = on_access {
            on_access(Ok(granted()));
        }
    }

    /// The titles on screen, by slot.
    fn titles(&self) -> Vec<(usize, String)> {
        let screen = self.lock();
        let shown = screen.shown.iter().enumerate();
        shown
            .filter_map(|(slot, content)| Some((slot, content.as_ref()?.title.clone())))
            .collect()
    }

    fn take_ends(&self) -> Vec<Option<usize>> {
        std::mem::take(&mut self.lock().ends)
    }

    fn answer_next_show(&self, answer: Result<ShowReply, PluginError>) {
        self.lock().answer = Some(answer);
    }

    fn fail_ends(&self, count: usize) {
        self.lock().failing_ends = count;
    }

    /// The next show waits inside the surface, before its post.
    fn hold_next_show(&self) -> (Receiver<()>, Sender<()>) {
        let (gate, came, go) = gate();
        self.lock().show_gate = Some(gate);
        (came, go)
    }

    /// The next removal waits inside the surface.
    fn hold_next_end(&self) -> (Receiver<()>, Sender<()>) {
        let (gate, came, go) = gate();
        self.lock().end_gate = Some(gate);
        (came, go)
    }

    /// The platform takes the post that a show gave up on.
    fn land_late_post(&self) {
        let (slot, content, late) = self.lock().late.take().expect("a late post");
        self.lock().shown[slot] = Some(content);
        late.landed();
    }

    fn remove(&self, slot: Option<usize>) -> Result<Removal, PluginError> {
        let gate = self.lock().end_gate.take();
        pass(gate);
        let mut screen = self.lock();
        screen.ends.push(slot);
        if std::mem::take(&mut screen.panics) {
            drop(screen);
            panic!("the fake panics");
        }
        if screen.failing_ends > 0 {
            screen.failing_ends -= 1;
            return Err(screen.end_error.clone().unwrap_or_else(failure));
        }
        if screen.overtaking_ends > 0 {
            screen.overtaking_ends -= 1;
            return Ok(Removal::Asked);
        }
        match slot {
            Some(slot) => screen.shown[slot] = None,
            None => screen.shown = Default::default(),
        }
        Ok(Removal::Done)
    }
}

impl LiveSurface for Arc<FakeScreen> {
    fn access(&self) -> Result<Access, PluginError> {
        self.lock().others += 1;
        Ok(granted())
    }

    fn request_notifications(&self, on_access: OnAccess) {
        let mut screen = self.lock();
        screen.others += 1;
        screen.on_access = Some(on_access);
    }

    fn open_promotion_settings(&self) -> Result<bool, PluginError> {
        self.lock().others += 1;
        Ok(true)
    }

    fn keeps_off_lock_screen(&self) -> bool {
        self.lock().hides
    }

    fn removes_stale_posts(&self) -> bool {
        !self.lock().leaves_stale_posts
    }

    fn show(
        &self,
        slot: usize,
        is_first: bool,
        content: &PostedContent<'_>,
        late: LatePost,
    ) -> Result<ShowReply, PluginError> {
        let gate = self.lock().show_gate.take();
        pass(gate);
        let mut screen = self.lock();
        screen.firsts.push(is_first);
        if std::mem::take(&mut screen.panics) {
            drop(screen);
            panic!("the fake panics");
        }
        if std::mem::take(&mut screen.keeps_late) {
            screen.late = Some((slot, owned(content), late));
            if screen.lands_at_once {
                drop(screen);
                self.land_late_post();
            }
            return Err(failure());
        }
        if let Some(answer) = screen.answer.take() {
            return answer;
        }
        screen.posts.push((slot, owned(content)));
        screen.shown[slot] = Some(owned(content));
        if std::mem::take(&mut screen.panics_after_post) {
            drop(screen);
            panic!("the fake panics");
        }
        Ok(SHOWN)
    }

    fn end(&self, slot: usize) -> Result<Removal, PluginError> {
        self.remove(Some(slot))
    }

    fn end_all(&self) -> Result<Removal, PluginError> {
        self.remove(None)
    }
}

/// An engine over a fake screen, with a clock that only the test moves, and its driver.
struct Desk {
    screen: Arc<FakeScreen>,
    engine: Arc<LiveUpdateEngine<Arc<FakeScreen>>>,
    driver: HalfDriver,
}

impl Desk {
    fn new() -> Desk {
        let screen = FakeScreen::new();
        let engine = Arc::new(LiveUpdateEngine::with_fake_clock(Arc::clone(&screen)));
        let driver = HalfDriver::new(Arc::clone(&engine) as Arc<dyn PlatformHalf>);
        Desk {
            screen,
            engine,
            driver,
        }
    }

    /// One whose first call was made, so its sweep is done.
    fn swept() -> Desk {
        let desk = Desk::new();
        assert_eq!(
            desk.call(super::ACCESS).answer(),
            Ok(vec![1, 2, 0, 0, 0, 0])
        );
        assert_eq!(desk.screen.take_ends(), [None]);
        desk
    }

    fn call(&self, method: u32) -> CallTicket {
        self.driver.call(method, Vec::new())
    }

    fn show(&self, id: u32, content: &LiveContent) -> CallTicket {
        self.driver.call(SHOW, wire::show(id, content).finish())
    }

    /// Shows `id` with a title, and waits until it is posted.
    fn posted(&self, id: u32, title: &str) -> CallTicket {
        let ticket = self.show(id, &titled(title));
        self.driver.wait_for_calls();
        ticket
    }

    fn end(&self, id: u32) -> CallTicket {
        self.driver.call(super::END, wire::end(id))
    }

    fn close(&self) {
        self.driver.close();
        self.driver.wait_for_hooks();
    }

    /// The live updates in play and the answers held, as `Debug` prints them.
    fn counts(&self) -> (usize, usize) {
        self.engine.shared.counts()
    }
}

fn titled(title: &str) -> LiveContent {
    LiveContent {
        title: title.to_owned(),
        ..LiveContent::default()
    }
}

/// A call made with no driver, whose answers come on the channel.
fn call_by_hand(
    method: u32,
    payload: Vec<u8>,
    is_cancelled: bool,
) -> (HalfCall, Receiver<Result<Vec<u8>, PluginError>>) {
    let (answer_to, answers) = mpsc::channel();
    let cancelled = Arc::new(is_cancelled.into());
    let answer_to = Mutex::new(answer_to);
    let answer = Arc::new(move |_, result| {
        let _ = answer_to
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(result);
    });
    let reply = HalfReply::new(1, true, cancelled, answer);
    (HalfCall::new(1, method, true, payload, reply), answers)
}

/// The answer of a show that was posted.
fn shown() -> Result<Vec<u8>, PluginError> {
    Ok(vec![0, 3])
}
