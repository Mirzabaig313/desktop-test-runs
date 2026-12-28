//! Random orders of an app's calls over a screen that fails, hangs and is late, always the same
//! ones: nothing that ended may be left once it works again.

use std::collections::VecDeque;
use std::fmt::Write;
use std::sync::Condvar;

use super::*;
use crate::platform::{END, END_ALL, MAX_CLOSE_REMOVAL_MS};

const SEED: u64 = 0x6c69_7665_2075_7064;

/// How long a post is on its way at most: less than the second removal waits.
const ON_ITS_WAY_MS: u32 = 900;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A removal is over when it is answered.
    Prompt,
    /// It is only asked for, and can overtake a post.
    OnlyAsks,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trouble {
    Fails,
    Panics,
    /// It is answered, and lands later.
    IsLate,
    /// It fails with its `LatePost` kept, and lands later.
    GivesUp,
    IsOff,
    IsRemoved,
}

struct OnItsWay {
    slot: usize,
    title: String,
    /// `None` for one that its surface gave up on.
    left_ms: Option<u32>,
    late: Option<LatePost>,
}

#[derive(Default)]
struct Things {
    shown: [Option<String>; MAX_LIVE_UPDATES],
    on_their_way: Vec<OnItsWay>,
    show: Option<Trouble>,
    failing_ends: u32,
    /// The next removal hangs until the screen recovers.
    hangs: bool,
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

    fn titles(&self) -> Vec<String> {
        self.lock().shown.iter().flatten().cloned().collect()
    }

    fn land(&self, is_over: impl Fn(&OnItsWay) -> bool) {
        let mut things = self.lock();
        let landed: Vec<OnItsWay> = things.on_their_way.extract_if(.., |p| is_over(p)).collect();
        for post in &landed {
            things.shown[post.slot] = Some(post.title.clone());
        }
        drop(things);
        for late in landed.into_iter().filter_map(|post| post.late) {
            late.landed();
        }
    }

    fn pass_time(&self, millis: u32) {
        for post in &mut self.lock().on_their_way {
            post.left_ms = post.left_ms.map(|left| left.saturating_sub(millis));
        }
        self.land(|post| post.left_ms == Some(0));
    }

    /// No call fails from now on. What hangs still does.
    fn mend(&self) {
        let mut things = self.lock();
        things.show = None;
        things.failing_ends = 0;
        things.hangs = false;
    }

    fn recover(&self) {
        self.mend();
        self.lock().is_stuck = false;
        self.recovered.notify_all();
        self.land(|_| true);
    }

    fn disturb(&self, choice: u32) {
        let of_show = [
            Trouble::Fails,
            Trouble::Panics,
            Trouble::IsLate,
            Trouble::GivesUp,
            Trouble::IsOff,
            Trouble::IsRemoved,
        ];
        let kind = choice / 8;
        match choice % 8 {
            0..4 => self.lock().show = Some(of_show[(kind % 6) as usize]),
            4 | 5 => self.lock().failing_ends = 1 + kind % 3,
            6 => self.lock().hangs = true,
            _ => self.land(|post| post.late.is_some()),
        }
    }

    fn remove(&self, slots: std::ops::Range<usize>) -> Result<Removal, PluginError> {
        let mut things = self.lock();
        if std::mem::take(&mut things.hangs) {
            things.is_stuck = true;
            let waited = self
                .recovered
                .wait_timeout_while(things, HANG_GUARD, |things| things.is_stuck);
            drop(waited);
            return Err(failure());
        }
        if things.failing_ends > 0 {
            things.failing_ends -= 1;
            return Err(failure());
        }
        things.shown[slots].fill(None);
        Ok(match self.kind {
            Kind::Prompt => Removal::Done,
            Kind::OnlyAsks => Removal::Asked,
        })
    }
}

struct Handle(Arc<Model>);

impl LiveSurface for Handle {
    fn access(&self) -> Result<Access, PluginError> {
        Ok(granted())
    }

    fn request_notifications(&self, on_access: OnAccess) {
        on_access(Ok(granted()));
    }

    fn open_promotion_settings(&self) -> Result<bool, PluginError> {
        Ok(true)
    }

    fn keeps_off_lock_screen(&self) -> bool {
        true
    }

    fn removes_stale_posts(&self) -> bool {
        true
    }

    fn show(
        &self,
        slot: usize,
        _: bool,
        content: &PostedContent<'_>,
        late: LatePost,
    ) -> Result<ShowReply, PluginError> {
        let mut things = self.0.lock();
        let trouble = things.show.take();
        let title = content.title.to_owned();
        match trouble {
            Some(Trouble::Fails) => return Err(failure()),
            Some(Trouble::IsOff) => return Ok(reply(Outcome::NotificationsOff)),
            Some(Trouble::IsRemoved) => return Ok(reply(Outcome::Removed)),
            _ => {}
        }
        // What is on its way in the slot lands first, and is replaced at once.
        let is_older = |post: &OnItsWay| post.slot != slot || post.late.is_some();
        things.on_their_way.retain(is_older);
        let mut on_its_way = OnItsWay {
            slot,
            title,
            left_ms: Some(ON_ITS_WAY_MS),
            late: None,
        };
        match trouble {
            Some(Trouble::IsLate) if self.0.kind == Kind::OnlyAsks => {
                things.on_their_way.push(on_its_way);
                return Ok(SHOWN);
            }
            Some(Trouble::GivesUp) => {
                on_its_way.left_ms = None;
                on_its_way.late = Some(late);
                things.on_their_way.push(on_its_way);
                return Err(failure());
            }
            _ => things.shown[slot] = Some(on_its_way.title),
        }
        drop(things);
        assert!(trouble != Some(Trouble::Panics), "the model panics");
        Ok(SHOWN)
    }

    fn end(&self, slot: usize) -> Result<Removal, PluginError> {
        self.0.remove(slot..slot + 1)
    }

    fn end_all(&self) -> Result<Removal, PluginError> {
        self.0.remove(0..MAX_LIVE_UPDATES)
    }
}

/// A small generator (splitmix64), which needs no package.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % u64::from(limit)) as u32
    }
}

struct Order {
    model: Arc<Model>,
    engine: Arc<LiveUpdateEngine<Handle>>,
    /// The live updates that the app has not ended, by id, each with its titles.
    live: VecDeque<(u32, Vec<String>)>,
    /// The titles that have to be gone once the screen works.
    over: Vec<String>,
    last_id: u32,
    last_title: u32,
    steps: String,
}

impl Order {
    fn on(kind: Kind) -> Order {
        let model = Model::new(kind);
        let engine = LiveUpdateEngine::with_fake_clock(Handle(Arc::clone(&model)));
        Order {
            model,
            engine: Arc::new(engine),
            live: VecDeque::new(),
            over: Vec::new(),
            last_id: 0,
            last_title: 0,
            steps: String::new(),
        }
    }

    fn note(&mut self, step: std::fmt::Arguments<'_>) {
        // A write to a `String` does not fail.
        let _ = writeln!(self.steps, "  {step}");
    }

    fn title(&mut self) -> String {
        self.last_title += 1;
        format!("title {}", self.last_title)
    }

    /// Returns the first thing that is wrong at a close beside a removal that hangs.
    fn step(&mut self, random: &mut Random) -> Result<(), String> {
        match random.below(100) {
            0..25 => {
                self.last_id += 1;
                let id = self.last_id;
                self.show(id)?;
            }
            25..40 if !self.live.is_empty() => {
                let at = random.below(self.live.len() as u32) as usize;
                let id = self.live[at].0;
                self.show(id)?;
            }
            40..58 if !self.live.is_empty() => {
                let at = random.below(self.live.len() as u32) as usize;
                let (id, titles) = self.live.remove(at).expect("it is in the list");
                self.over.extend(titles);
                self.note(format_args!("end {id}"));
                self.call(END, wire::end(id))?;
            }
            58..68 => {
                self.end_every_one();
                self.note(format_args!("end all"));
                self.call(END_ALL, Vec::new())?;
            }
            68..86 => {
                let choice = random.below(u32::MAX);
                self.note(format_args!("disturb {choice}"));
                self.model.disturb(choice);
            }
            86..94 => {
                let wait_ms = [50, 400, 1_000, 5_000][random.below(4) as usize];
                self.note(format_args!("{wait_ms} ms"));
                self.pass(wait_ms);
                self.look_for_a_hang()?;
            }
            94..98 => self.restart(random)?,
            _ => {}
        }
        Ok(())
    }

    fn end_every_one(&mut self) {
        let ended = std::mem::take(&mut self.live);
        self.over
            .extend(ended.into_iter().flat_map(|(_, titles)| titles));
    }

    fn show(&mut self, id: u32) -> Result<(), String> {
        let title = self.title();
        self.note(format_args!("show {id}: {title}"));
        let request = wire::show(id, &titled(&title)).finish();
        match self.live.iter_mut().find(|(live, _)| *live == id) {
            Some((_, titles)) => titles.push(title),
            None => self.live.push_back((id, vec![title])),
        }
        let answer = self.call(SHOW, request)?;
        // The app's half ends one that was refused, that the system removed or whose show failed.
        if answer.is_some_and(|answer| answer != shown()) {
            let at = self.live.iter().position(|(live, _)| *live == id);
            if let Some((_, titles)) = at.and_then(|at| self.live.remove(at)) {
                self.over.extend(titles);
                self.call(END, wire::end(id))?;
            }
        }
        Ok(())
    }

    fn pass(&self, millis: u32) {
        self.model.pass_time(millis);
        self.engine.advance(millis);
    }

    /// Returns the answer when it came at once.
    fn call(
        &mut self,
        method: u32,
        payload: Vec<u8>,
    ) -> Result<Option<Result<Vec<u8>, PluginError>>, String> {
        let (call, answers) = call_by_hand(method, payload, false);
        let engine = Arc::clone(&self.engine);
        // Its own thread catches the panic of a show, as a host does.
        let running = std::thread::spawn(move || engine.call(call));
        let begun = std::time::Instant::now();
        while !running.is_finished() {
            assert!(begun.elapsed() < 3 * HANG_GUARD, "the call never returns");
            if self.model.lock().is_stuck {
                return self.close_beside_a_hang().map(|()| None);
            }
            std::thread::sleep(Duration::from_micros(20));
        }
        let _ = running.join();
        Ok(answers.try_recv().ok())
    }

    /// Waits until the pace thread did what was due. When it hangs in a removal, the app closes.
    fn look_for_a_hang(&mut self) -> Result<(), String> {
        let begun = std::time::Instant::now();
        while !self.engine.has_paused() {
            if self.model.lock().is_stuck {
                return self.close_beside_a_hang();
            }
            assert!(begun.elapsed() < HANG_GUARD, "the pace thread never pauses");
            std::thread::sleep(Duration::from_micros(50));
        }
        Ok(())
    }

    /// The app closes while a removal hangs. What can be removed beside it is gone when the close
    /// returned, on a screen that removes at once.
    fn close_beside_a_hang(&mut self) -> Result<(), String> {
        self.note(format_args!("close beside a hang"));
        self.model.mend();
        self.close();
        let left = self.model.titles();
        if self.model.kind == Kind::Prompt && !left.is_empty() {
            return Err(format!("{} left beside a hang", left.len()));
        }
        self.model.recover();
        self.start_again();
        Ok(())
    }

    fn close(&mut self) {
        self.end_every_one();
        let engine = Arc::clone(&self.engine);
        let running = std::thread::spawn(move || engine.close());
        let mut looks = 0_u32;
        let begun = std::time::Instant::now();
        while !running.is_finished() {
            assert!(begun.elapsed() < 3 * HANG_GUARD, "the close never returns");
            looks += 1;
            // Real time for the threads, then the engine's own. The close waits its bound for the
            // removal beside one that hangs, so the clock stands still until that one is over. One
            // that plainly does not come has the whole bound pass at once, well before the hang
            // itself ends and all is removed after it.
            let awaits_removal = self.model.kind == Kind::Prompt
                && self.model.lock().is_stuck
                && !self.model.titles().is_empty();
            if awaits_removal && begun.elapsed() > HANG_GUARD / 2 {
                self.engine.advance(MAX_CLOSE_REMOVAL_MS);
            } else if looks.is_multiple_of(20) && !awaits_removal {
                self.engine.advance(50);
            }
            std::thread::sleep(Duration::from_micros(50));
        }
        let _ = running.join();
    }

    fn start_again(&mut self) {
        self.wait_until_idle();
        let engine = LiveUpdateEngine::with_fake_clock(Handle(Arc::clone(&self.model)));
        self.engine = Arc::new(engine);
    }

    fn wait_until_idle(&self) {
        let begun = std::time::Instant::now();
        while !self.engine.is_idle() {
            assert!(begun.elapsed() < HANG_GUARD, "the engine is never idle");
            std::thread::sleep(Duration::from_micros(100));
            self.pass(500);
        }
    }

    /// The app ends, by a crash or a close, and starts again.
    fn restart(&mut self, random: &mut Random) -> Result<(), String> {
        self.model.recover();
        if random.below(2) == 0 {
            let title = self.title();
            let slot = random.below(MAX_LIVE_UPDATES as u32) as usize;
            self.close();
            self.start_again();
            self.note(format_args!("start after a crash that left {title}"));
            self.model.lock().shown[slot] = Some(title.clone());
            // Some call of the new run, or one that is still queued when it closes.
            self.over.push(title);
            if random.below(2) == 0 {
                self.note(format_args!("access"));
                return self.call(crate::platform::ACCESS, Vec::new()).map(drop);
            }
        }
        // It waits in the host's queue, or a thread took it and is slower than the close.
        let is_taken = random.below(2) == 0;
        let (call, _answers) = call_by_hand(END_ALL, Vec::new(), true);
        if is_taken {
            self.note(format_args!("close, with an end all behind it"));
            self.close();
            self.engine.call(call);
        } else {
            self.note(format_args!("end all in the queue, and a close"));
            self.engine.unrun(call);
            self.close();
        }
        self.start_again();
        self.look()
    }

    fn look(&self) -> Result<(), String> {
        let shown = self.model.titles();
        let left = shown.iter().find(|title| self.over.contains(title));
        left.map_or(Ok(()), |title| Err(format!("{title} is left")))
    }

    fn run(&mut self, random: &mut Random) -> Result<(), String> {
        for _ in 0..12 + random.below(20) {
            self.step(random)?;
        }
        self.model.recover();
        self.wait_until_idle();
        self.look()
    }
}

/// For a longer look: `FRAMEBIND_LIVE_ORDERS=2000`.
fn orders() -> u32 {
    let asked = std::env::var("FRAMEBIND_LIVE_ORDERS").ok();
    asked.and_then(|asked| asked.parse().ok()).unwrap_or(150)
}

fn check(kind: Kind) {
    let count = orders();
    let mut left: Vec<String> = Vec::new();
    for number in 0..count {
        let mut random = Random(SEED ^ u64::from(number).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut order = Order::on(kind);
        if let Err(fault) = order.run(&mut random) {
            order.model.recover();
            left.push(format!("order {number}: {fault}\n{}", order.steps));
        }
    }
    let first = left.first();
    assert!(
        first.is_none(),
        "{} of {count} orders leave something. The first is {}",
        left.len(),
        first.map_or("", String::as_str)
    );
}

#[test]
fn a_prompt_screen_keeps_nothing_that_ended() {
    check(Kind::Prompt);
}

#[test]
fn a_screen_that_only_asks_keeps_nothing_that_ended() {
    check(Kind::OnlyAsks);
}
