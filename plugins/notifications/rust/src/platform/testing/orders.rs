//! Random orders of an app's calls over a system that fails, hangs and is late, and what has to be
//! true once it works again.

use std::fmt::Write;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use framebind_core::plugin::{HalfCall, HalfReply, PlatformHalf, PluginError};

use super::{
    Awaited, HANG_GUARD, awaited, engine_with_held_clock, pass_time, run_until_idle_beside,
};
use crate::platform::{CLEAR, NoticeEngine, NoticeSurface, REMOVE, SCHEDULE, SHOW, TapSink};
use crate::posted::PostedNotification;
use crate::{NotificationId, wire};

/// The same orders in every run.
const SEED: u64 = 0x6672_616d_6562_696e;

/// Past every order's own time but for the last wait.
const SCHEDULE_AHEAD_MS: u32 = 60_000;

/// Few, so that calls meet on one.
const ORDER_IDS: [u32; 3] = [0, 7, 23];

/// A fake of a half's system, for [`check_random_orders`]. It outlives a run of the app, as what is
/// on screen does. Each notification is known by its title.
///
/// For the tests of a half, [outside the version promise](framebind_core#what-is-promised).
pub trait TestSystem: Send + Sync + 'static {
    /// The half's surface.
    type Surface: NoticeSurface;

    /// The surface for a new run of the app, over this system.
    fn surface(self: &Arc<Self>, taps: TapSink) -> Self::Surface;

    /// The id and the title of each notification of the half's on screen.
    fn on_screen(&self) -> Vec<(NotificationId, String)>;

    /// The same for each that is scheduled and has not come.
    fn scheduled(&self) -> Vec<(NotificationId, String)>;

    /// Something goes wrong from now on, or late, chosen by `choice`, any number: a post that fails
    /// and lands later, a removal that fails, a method that hangs, a scheduled one whose time
    /// comes. What the system does with a post that its surface has dropped has to be over before a
    /// second passed ([`pass_time`](Self::pass_time)), and before a later post of the id.
    fn disturb(&self, choice: u32);

    /// `millis` pass. For a system that is late by a time of its own.
    fn pass_time(&self, millis: u32) {
        let _ = millis;
    }

    /// Whether a method of the surface hangs; `None` for a system that does not say. It is asked over
    /// and over while a method runs, so a time of the system's own can pass here.
    ///
    /// Where it says so, time passes for the engine only while the call waits for a time or for a
    /// method that hangs. Where it does not, time runs beside the call, and on a busy machine the
    /// engine gives up on many a method that is only slow: the orders show less there.
    fn is_hanging(&self) -> Option<bool> {
        None
    }

    /// Everything works from now on: what hung returns, what is on its way lands.
    fn recover(&self);
}

/// Runs `orders` random orders of shows, schedules, removes, clears, waits, faults and restarts,
/// each over a new system of `make_system`, always the same ones. After each, once the system works
/// and time passed, it checks that
///
/// - nothing is on screen or scheduled that was posted before a clear, or before a remove of its
///   id;
/// - what was taken last under an id, with no removal behind it, is still there.
///
/// Before a restart the system recovers, so that the removals of the close hold, and at some of
/// them the last clear or remove is still in the host's queue.
///
/// For the tests of a half, [outside the version promise](framebind_core#what-is-promised).
///
/// # Panics
///
/// When one of the two is not so, with the number of the order and its steps.
pub fn check_random_orders<T: TestSystem>(make_system: impl Fn() -> Arc<T>, orders: u32) {
    for number in 0..orders {
        let mut random = Random(SEED ^ u64::from(number).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut order = Order::on(make_system());
        for _ in 0..12 + random.below(20) {
            order.step(&mut random);
        }
        if let Err(fault) = order.finish() {
            panic!("order {number}: {fault}\n{}", order.steps);
        }
    }
}

/// A small generator (splitmix64), which needs no package.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, limit: u32) -> u32 {
        // The remainder is under `limit`.
        (self.next() % u64::from(limit)) as u32
    }

    fn id(&mut self) -> NotificationId {
        let at = self.below(ORDER_IDS.len() as u32) as usize;
        NotificationId::new(ORDER_IDS[at])
    }
}

type Answers = Receiver<Result<Vec<u8>, PluginError>>;

enum Asked {
    Post {
        id: NotificationId,
        title: String,
        is_show: bool,
        answers: Answers,
    },
    /// `None` for a clear.
    Removal(Option<NotificationId>),
}

struct Order<T: TestSystem> {
    system: Arc<T>,
    engine: NoticeEngine<T::Surface>,
    asked: Vec<Asked>,
    /// For the message of a failure.
    steps: String,
}

fn half_call(method: u32, payload: Vec<u8>) -> (HalfCall, Answers) {
    let (answer_to, answers) = mpsc::channel();
    let answer_to = Mutex::new(answer_to);
    let answer = Arc::new(move |_, result| {
        let answer_to = answer_to.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = answer_to.send(result);
    });
    let reply = HalfReply::new(1, true, Arc::default(), answer);
    (HalfCall::new(1, method, true, payload, reply), answers)
}

impl<T: TestSystem> Order<T> {
    fn on(system: Arc<T>) -> Order<T> {
        let engine = engine_with_held_clock(|taps| system.surface(taps));
        Order {
            system,
            engine,
            asked: Vec::new(),
            steps: String::new(),
        }
    }

    fn note(&mut self, step: std::fmt::Arguments<'_>) {
        // A write to a `String` does not fail.
        let _ = writeln!(self.steps, "  {step}");
    }

    fn step(&mut self, random: &mut Random) {
        match random.below(100) {
            0..34 => self.post(random.id(), true),
            34..48 => self.post(random.id(), false),
            48..58 => self.remove(Some(random.id()), true),
            58..72 => self.remove(None, true),
            72..88 => {
                let choice = random.below(u32::MAX);
                self.note(format_args!("disturb {choice}"));
                self.system.disturb(choice);
            }
            88..95 => {
                const WAITS_MS: [u32; 6] = [50, 400, 1_000, 1_250, 5_000, 30_000];
                let wait_ms = WAITS_MS[random.below(6) as usize];
                self.note(format_args!("{wait_ms} ms"));
                self.pass(wait_ms);
            }
            _ => self.restart(random),
        }
    }

    fn pass(&self, millis: u32) {
        self.system.pass_time(millis);
        pass_time(&self.engine, millis);
    }

    fn post(&mut self, id: NotificationId, is_show: bool) {
        let title = format!("notice {}", self.asked.len());
        let kind = if is_show { "show" } else { "schedule" };
        self.note(format_args!("{kind} {}: {title}", id.number()));
        let notification = PostedNotification::new(&title);
        let (method, request) = if is_show {
            (SHOW, wire::show(id, &notification))
        } else {
            let request = wire::schedule(id, SCHEDULE_AHEAD_MS, &notification);
            (SCHEDULE, request)
        };
        let (call, answers) = half_call(method, request.finish());
        self.run(|engine| engine.call(call));
        self.asked.push(Asked::Post {
            id,
            title,
            is_show,
            answers,
        });
    }

    /// With `runs` false the call never gets a thread, since the app closes next.
    fn remove(&mut self, id: Option<NotificationId>, runs: bool) {
        let number = id.map(NotificationId::number);
        let waits = if runs { "" } else { ", in the queue" };
        self.note(format_args!("remove {number:?}{waits}"));
        let (call, _answers) = match id {
            Some(id) => half_call(REMOVE, wire::remove(id)),
            None => half_call(CLEAR, Vec::new()),
        };
        if runs {
            self.run(|engine| engine.call(call));
        } else {
            self.engine.unrun(call);
        }
        self.asked.push(Asked::Removal(id));
    }

    fn restart(&mut self, random: &mut Random) {
        self.system.recover();
        match random.below(3) {
            0 => self.remove(None, false),
            1 => self.remove(Some(random.id()), false),
            _ => {}
        }
        self.note(format_args!("restart"));
        self.run(PlatformHalf::close);
        self.wait_until_idle();
        let system = Arc::clone(&self.system);
        self.engine = engine_with_held_clock(|taps| system.surface(taps));
    }

    /// Has time pass while the call does not return: it may wait for a time, or for a method that hangs.
    fn run(&self, call: impl FnOnce(&NoticeEngine<T::Surface>) + Send) {
        let engine = &self.engine;
        let mut is_stuck = false;
        std::thread::scope(|scope| {
            let running = scope.spawn(|| call(engine));
            let caller = running.thread().id();
            let start = Instant::now();
            let mut looks = 0_u32;
            while !running.is_finished() {
                if start.elapsed() >= 3 * HANG_GUARD {
                    // Its limits end it, and the test fails in place of waiting for it for good.
                    is_stuck = true;
                    self.pass(1_250);
                }
                looks += 1;
                match (self.system.is_hanging(), awaited(engine, caller)) {
                    (None, _) if looks.is_multiple_of(8) => self.pass(250),
                    (Some(_), Some(Awaited::Time)) => self.pass(250),
                    // Until the engine gives up on it: nothing else happens meanwhile.
                    (Some(true), Some(Awaited::Method)) => self.pass(1_250),
                    _ => {}
                }
                std::thread::sleep(Duration::from_micros(20));
            }
        });
        assert!(!is_stuck, "a call never returns\n{}", self.steps);
    }

    fn wait_until_idle(&self) {
        let is_hanging = || self.system.is_hanging() == Some(true);
        run_until_idle_beside(&self.engine, 500, is_hanging, || {
            self.system.pass_time(500);
        });
    }

    /// The system works again and time passes. Returns the first thing that is wrong then.
    fn finish(&mut self) -> Result<(), String> {
        self.system.recover();
        self.wait_until_idle();
        let on_screen = self.system.on_screen();
        let scheduled = self.system.scheduled();
        for (id, title) in on_screen.iter().chain(&scheduled) {
            let posted = |asked: &Asked| match asked {
                Asked::Post { title: own, .. } => own == title,
                Asked::Removal(_) => false,
            };
            let at = self.asked.iter().position(posted);
            let at = at.ok_or_else(|| format!("nobody posted {title}"))?;
            let takes_it = |asked: &Asked| match asked {
                Asked::Removal(removed) => removed.is_none_or(|removed| removed == *id),
                Asked::Post { .. } => false,
            };
            if self.asked[at..].iter().any(takes_it) {
                return Err(format!("{title} is left behind its removal"));
            }
        }
        let is_there = |id, title: &str, places: &[&[(NotificationId, String)]]| {
            let mut all = places.iter().copied().flatten();
            all.any(|(at, own)| *at == id && own == title)
        };
        for id in ORDER_IDS.map(NotificationId::new) {
            let concerns = |asked: &&Asked| match asked {
                Asked::Removal(removed) => removed.is_none_or(|removed| removed == id),
                Asked::Post { id: posted, .. } => *posted == id,
            };
            let Some(Asked::Post {
                title,
                is_show,
                answers,
                ..
            }) = self.asked.iter().rfind(concerns)
            else {
                continue;
            };
            // One that failed, or whose answer the close took, may be there or not.
            if answers.try_recv() != Ok(Ok(vec![0])) {
                continue;
            }
            let places: &[&[_]] = if *is_show {
                &[&on_screen]
            } else {
                &[&scheduled, &on_screen]
            };
            if !is_there(id, title, places) {
                return Err(format!("{title} was taken away"));
            }
        }
        Ok(())
    }
}
