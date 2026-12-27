//! The engine over a fake system and a fake clock, run by the driver as a host runs a half.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_core::plugin::{HalfCall, HalfReply, PlatformHalf, PluginError};
use framebind_test::plugin::half::{CallTicket, HalfDriver};

use super::{
    LatePost, NoticeEngine, NoticeSurface, OnAccess, PostAnswer, PostedLockScreen,
    PostedNotification, Removal, SurfaceError, SystemAbilities, TapSink, testing,
};
use crate::{MAX_NOTIFICATIONS, NotificationId, PermissionState, wire};

mod calls;
mod clears;
mod close;
mod hangs;
mod late;
mod order;
mod orders;
mod taps;

/// A hang guard only.
const HANG_GUARD: Duration = Duration::from_secs(10);

const IDS: usize = MAX_NOTIFICATIONS as usize;

/// Where a method says that it came, and what it waits for.
type Gate = (Sender<()>, Receiver<()>);

/// What the engine asked of the system.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Asked {
    Show(u32),
    Schedule(u32),
    RemoveShown(Vec<u32>),
    RemoveScheduled(Vec<u32>),
    Access,
    RequestAccess,
    OpenSettings,
    StartTaps,
    StopTaps,
    Close,
}

/// A notification as the system has it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Notice {
    title: String,
    text: Option<String>,
}

/// What the next calls of a removal answer in place of doing it; the last ones do it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    Fails,
    Panics,
    /// It is only asked for, and overtakes the post that it is for.
    IsOvertaken,
    /// The same, and the system says that it is done.
    Misses,
}

/// A system whose screen holds what was posted and not removed. It outlives an engine, as an
/// earlier run's notifications do.
struct System {
    state: Mutex<Inside>,
}

struct Inside {
    abilities: SystemAbilities,
    abilities_gate: Option<Gate>,
    shown: [Option<Notice>; IDS],
    scheduled: [Option<Notice>; IDS],
    asked: Vec<Asked>,
    /// The next posts answer this and post nothing, but for a `Taken`.
    answers: VecDeque<Result<PostAnswer, SurfaceError>>,
    /// The next post gives up, and what it posts waits in `late`.
    keeps_late: bool,
    late: Option<(u32, bool, Notice, LatePost)>,
    /// The next post drops its `LatePost` before it waits at its gate.
    drops_late_first: bool,
    /// The next post panics once it is on screen.
    panics_after_post: bool,
    shown_faults: VecDeque<Fault>,
    scheduled_faults: VecDeque<Fault>,
    post_gate: Option<Gate>,
    shown_gates: VecDeque<Gate>,
    /// The next removal that did its work waits here before it answers.
    removed_gate: Option<Gate>,
    scheduled_gate: Option<Gate>,
    question_gate: Option<Gate>,
    on_access: Option<OnAccess>,
    /// `stop_taps` waits here.
    stop_taps_gate: Option<Gate>,
    stop_taps_panics: bool,
    close_panics: bool,
    taps: Option<TapSink>,
}

fn pass(gate: Option<Gate>) {
    if let Some((came, go)) = gate {
        let _ = came.send(());
        let _ = go.recv_timeout(HANG_GUARD);
    }
}

fn gate() -> (Gate, Held) {
    let (came_to, came) = mpsc::channel();
    let (go, go_from) = mpsc::channel();
    ((came_to, go_from), Held { came, go })
}

/// The test's end of a method that waits.
struct Held {
    came: Receiver<()>,
    go: Sender<()>,
}

impl Held {
    fn wait_until_it_runs(&self) {
        self.came.recv_timeout(HANG_GUARD).expect("it runs");
    }

    fn let_go(&self) {
        self.go.send(()).expect("it waits");
    }
}

fn numbers(ids: &[NotificationId]) -> Vec<u32> {
    ids.iter().map(|id| id.number()).collect()
}

impl System {
    fn new() -> Arc<System> {
        let abilities = SystemAbilities {
            schedules_while_closed: true,
            asks_permission: true,
            ..SystemAbilities::none()
        };
        Arc::new(System {
            state: Mutex::new(Inside {
                abilities,
                abilities_gate: None,
                shown: std::array::from_fn(|_| None),
                scheduled: std::array::from_fn(|_| None),
                asked: Vec::new(),
                answers: VecDeque::new(),
                keeps_late: false,
                late: None,
                drops_late_first: false,
                panics_after_post: false,
                shown_faults: VecDeque::new(),
                scheduled_faults: VecDeque::new(),
                post_gate: None,
                shown_gates: VecDeque::new(),
                removed_gate: None,
                scheduled_gate: None,
                question_gate: None,
                on_access: None,
                stop_taps_gate: None,
                stop_taps_panics: false,
                close_panics: false,
                taps: None,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inside> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take_asked(&self) -> Vec<Asked> {
        std::mem::take(&mut self.lock().asked)
    }

    /// What it was asked to remove from the screen since the last take, the other calls forgotten.
    fn take_removals(&self) -> Vec<Vec<u32>> {
        let asked = self.take_asked().into_iter();
        let removals = asked.filter_map(|asked| match asked {
            Asked::RemoveShown(ids) => Some(ids),
            _ => None,
        });
        removals.collect()
    }

    /// The ids with something on screen.
    fn on_screen(&self) -> Vec<u32> {
        ids_with(&self.lock().shown)
    }

    fn scheduled(&self) -> Vec<u32> {
        ids_with(&self.lock().scheduled)
    }

    /// The time of the scheduled notification `id` comes.
    fn fire(&self, id: usize) {
        let mut inside = self.lock();
        let notice = inside.scheduled[id].take().expect("a scheduled one");
        inside.shown[id] = Some(notice);
    }

    fn removals_go(&self, faults: impl IntoIterator<Item = Fault>) {
        self.lock().shown_faults = faults.into_iter().collect();
    }

    fn hold_next_post(&self) -> Held {
        let (gate, held) = gate();
        self.lock().post_gate = Some(gate);
        held
    }

    fn hold_next_removal(&self) -> Held {
        let (gate, held) = gate();
        self.lock().shown_gates.push_back(gate);
        held
    }

    /// The system takes the post that the surface gave up on.
    fn land_late_post(&self) {
        let (id, is_show, notice, late) = self.lock().late.take().expect("a late post");
        let mut inside = self.lock();
        let ids = if is_show {
            &mut inside.shown
        } else {
            &mut inside.scheduled
        };
        ids[id as usize] = Some(notice);
        drop(inside);
        late.landed();
    }

    fn post(
        &self,
        id: NotificationId,
        is_show: bool,
        notification: &PostedNotification<'_>,
        late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        let mut late = Some(late);
        if std::mem::take(&mut self.lock().drops_late_first) {
            drop(late.take());
        }
        let gate = self.lock().post_gate.take();
        pass(gate);
        let mut inside = self.lock();
        let number = id.number();
        inside.asked.push(if is_show {
            Asked::Show(number)
        } else {
            Asked::Schedule(number)
        });
        let notice = Notice {
            title: notification.title.to_owned(),
            text: notification.text.map(str::to_owned),
        };
        if std::mem::take(&mut inside.keeps_late) {
            let late = late.expect("it was not dropped first");
            inside.late = Some((number, is_show, notice, late));
            return Err(SurfaceError::Failed);
        }
        let answer = inside.answers.pop_front().unwrap_or(Ok(PostAnswer::Taken));
        if answer != Ok(PostAnswer::Taken) {
            return answer;
        }
        if is_show {
            inside.shown[number as usize] = Some(notice);
        } else {
            inside.scheduled[number as usize] = Some(notice);
        }
        if std::mem::take(&mut inside.panics_after_post) {
            drop(inside);
            panic!("the fake panics");
        }
        answer
    }
}

fn ids_with(notices: &[Option<Notice>; IDS]) -> Vec<u32> {
    let ids = (0..).zip(notices);
    ids.filter(|(_, notice)| notice.is_some())
        .map(|(id, _)| id)
        .collect()
}

impl NoticeSurface for Arc<System> {
    fn abilities(&self) -> SystemAbilities {
        let gate = self.lock().abilities_gate.take();
        pass(gate);
        self.lock().abilities
    }

    fn access(&self) -> Result<PermissionState, SurfaceError> {
        self.lock().asked.push(Asked::Access);
        Ok(PermissionState::Denied)
    }

    fn request_access(&self, on_access: OnAccess) {
        let gate = self.lock().question_gate.take();
        pass(gate);
        let mut inside = self.lock();
        inside.asked.push(Asked::RequestAccess);
        inside.on_access = Some(on_access);
    }

    fn open_settings(&self) -> Result<bool, SurfaceError> {
        self.lock().asked.push(Asked::OpenSettings);
        Ok(true)
    }

    fn show(
        &self,
        id: NotificationId,
        notification: &PostedNotification<'_>,
        late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        self.post(id, true, notification, late)
    }

    fn schedule(
        &self,
        id: NotificationId,
        _after_ms: u32,
        notification: &PostedNotification<'_>,
        late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        self.post(id, false, notification, late)
    }

    fn remove_shown(&self, ids: &[NotificationId]) -> Result<Removal, SurfaceError> {
        let gate = self.lock().shown_gates.pop_front();
        pass(gate);
        let mut inside = self.lock();
        inside.asked.push(Asked::RemoveShown(numbers(ids)));
        match inside.shown_faults.pop_front() {
            Some(Fault::Fails) => return Err(SurfaceError::Failed),
            Some(Fault::IsOvertaken) => return Ok(Removal::Asked),
            Some(Fault::Misses) => return Ok(Removal::Done),
            Some(Fault::Panics) => {
                drop(inside);
                panic!("the fake panics");
            }
            None => {}
        }
        for id in ids {
            inside.shown[id.number() as usize] = None;
        }
        let gate = inside.removed_gate.take();
        drop(inside);
        pass(gate);
        Ok(Removal::Done)
    }

    fn remove_scheduled(&self, ids: &[NotificationId]) -> Result<(), SurfaceError> {
        let gate = self.lock().scheduled_gate.take();
        pass(gate);
        let mut inside = self.lock();
        inside.asked.push(Asked::RemoveScheduled(numbers(ids)));
        match inside.scheduled_faults.pop_front() {
            Some(Fault::Misses) => return Ok(()),
            Some(_) => return Err(SurfaceError::Failed),
            None => {}
        }
        for id in ids {
            inside.scheduled[id.number() as usize] = None;
        }
        Ok(())
    }

    fn start_taps(&self) {
        self.lock().asked.push(Asked::StartTaps);
    }

    fn stop_taps(&self) {
        let mut inside = self.lock();
        inside.asked.push(Asked::StopTaps);
        let (gate, panics) = (inside.stop_taps_gate.take(), inside.stop_taps_panics);
        let taps = inside.taps.clone();
        drop(inside);
        // The end of a half's taps can bring one more.
        if let Some(taps) = taps {
            taps.tell(9, 9);
        }
        pass(gate);
        assert!(!panics, "the fake panics");
    }

    fn close(&self) {
        let mut inside = self.lock();
        inside.asked.push(Asked::Close);
        let panics = inside.close_panics;
        drop(inside);
        assert!(!panics, "the fake panics");
    }
}

/// An engine over a fake system, with a clock that only the test moves, and its driver.
struct Desk {
    system: Arc<System>,
    engine: Arc<NoticeEngine<Arc<System>>>,
    driver: HalfDriver,
}

impl Desk {
    fn new() -> Desk {
        Desk::on(System::new())
    }

    /// A run of the app on `system`.
    fn on(system: Arc<System>) -> Desk {
        let surface = Arc::clone(&system);
        let engine = Arc::new(testing::engine_with_held_clock(|taps| {
            surface.lock().taps = Some(taps);
            surface
        }));
        let driver = HalfDriver::new(Arc::clone(&engine) as Arc<dyn PlatformHalf>);
        Desk {
            system,
            engine,
            driver,
        }
    }

    fn call(&self, method: u32) -> CallTicket {
        self.driver.call(method, Vec::new())
    }

    fn show(&self, id: u32, title: &str) -> CallTicket {
        self.driver.call(super::SHOW, show_request(id, title))
    }

    /// Shows `id`, and waits until the engine did what it does before the answer.
    fn shown(&self, id: u32) -> CallTicket {
        let ticket = self.show(id, "shown");
        self.driver.wait_for_calls();
        ticket
    }

    fn schedule(&self, id: u32) -> CallTicket {
        self.driver.call(super::SCHEDULE, schedule_request(id))
    }

    /// Schedules `id` behind a removal, whose second one it waits for, and has that time pass.
    fn schedule_behind_a_removal(&self, id: u32) -> Result<Vec<u8>, PluginError> {
        let ticket = self.schedule(id);
        loop {
            if let Some(answer) = ticket.try_answer() {
                return answer;
            }
            self.engine.advance(100);
            std::thread::sleep(Duration::from_micros(100));
        }
    }

    fn remove(&self, id: u32) -> CallTicket {
        self.driver.call(super::REMOVE, wire::remove(at(id)))
    }

    fn clear(&self) -> CallTicket {
        self.call(super::CLEAR)
    }

    /// Waits until a post of `id` reached the system. No time passes.
    fn wait_until_it_showed(&self, id: u32) {
        let start = std::time::Instant::now();
        while !self.system.lock().asked.contains(&Asked::Show(id)) {
            assert!(start.elapsed() < HANG_GUARD, "nothing was posted");
            std::thread::yield_now();
        }
    }

    /// Waits until nothing is on screen. No time passes.
    fn wait_until_empty(&self) {
        let start = std::time::Instant::now();
        while !self.system.on_screen().is_empty() {
            assert!(start.elapsed() < HANG_GUARD, "text is left on screen");
            std::thread::yield_now();
        }
    }

    /// Has time pass until the engine has nothing left to do.
    fn idle(&self) {
        testing::run_until_idle(&self.engine, 500, || {});
    }

    /// What an earlier run could have left under `id`: the engine knows nothing of it.
    fn shown_again_as_old(&self, id: usize) {
        self.system.lock().shown[id] = Some(Notice {
            title: "old".to_owned(),
            text: None,
        });
    }

    fn close(&self) {
        self.driver.close();
        self.driver.wait_for_hooks();
    }
}

fn at(number: u32) -> NotificationId {
    NotificationId::try_new(number).expect("an id of the test's is in range")
}

fn show_request(id: u32, title: &str) -> Vec<u8> {
    wire::show(at(id), &PostedNotification::new(title)).finish()
}

fn schedule_request(id: u32) -> Vec<u8> {
    wire::schedule(at(id), 60_000, &PostedNotification::new("later")).finish()
}

fn every_number() -> Vec<u32> {
    (0..MAX_NOTIFICATIONS).collect()
}

/// Every number but `id`.
fn all_but(id: u32) -> Vec<u32> {
    every_number().into_iter().filter(|n| *n != id).collect()
}

/// A call made with no driver, whose answers come on the channel.
fn call_by_hand(
    method: u32,
    payload: Vec<u8>,
    is_cancelled: bool,
) -> (HalfCall, Receiver<Result<Vec<u8>, PluginError>>) {
    let (answer_to, answers) = mpsc::channel();
    let answer_to = Mutex::new(answer_to);
    let answer = Arc::new(move |_, result| {
        let answer_to = answer_to.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = answer_to.send(result);
    });
    let reply = HalfReply::new(1, true, Arc::new(is_cancelled.into()), answer);
    (HalfCall::new(1, method, true, payload, reply), answers)
}

/// The answer of a call that did what it was asked, for a show and a schedule.
fn done() -> Result<Vec<u8>, PluginError> {
    Ok(vec![0])
}

/// The answer of a remove and a clear that held, or was asked for.
fn gone() -> Result<Vec<u8>, PluginError> {
    Ok(Vec::new())
}

/// The answer of every call that the system did not carry out.
fn failed() -> Result<Vec<u8>, PluginError> {
    Err(super::shared::to_plugin_error(SurfaceError::Failed))
}
