//! What the person does and must see, case by case, on a thread of its own.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use framebind_core::plugin::Writer;
use framebind_plugin_live_update::platform::{END_ALL, SHOW as SHOW_LIVE};
use framebind_plugin_live_update_apple::LiveUpdateHalf;
use framebind_plugin_notifications::platform::{
    ABILITIES, CLEAR, OPEN_SETTINGS, REMOVE, REQUEST_ACCESS, SCHEDULE, SHOW,
};
use framebind_plugin_notifications_apple::NotificationsHalf;
use framebind_test::plugin::half::{CallTicket, EventLog, HalfDriver};

use super::person::Person;
use super::{app, taps};

/// The exit code of a run with a person that may not post.
const NOT_ALLOWED: i32 = 2;

const HIDDEN: u8 = 0;
const SHOWN: u8 = 2;

const SILENT: u8 = 0;
const NORMAL: u8 = 1;

/// The half, run as a host runs it, and the taps it told.
pub struct Notes {
    driver: HalfDriver,
    taps: EventLog,
}

/// A notification of the check's.
pub struct Content<'a> {
    id: u32,
    title: &'a str,
    importance: u8,
    lock_screen: u8,
    pub place: u32,
}

impl<'a> Content<'a> {
    /// One with the text "Some text", shown on a locked screen too.
    pub fn new(id: u32, title: &'a str) -> Content<'a> {
        Content {
            id,
            title,
            importance: NORMAL,
            lock_screen: SHOWN,
            place: 0,
        }
    }

    fn request(&self, after_ms: Option<u32>) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(1).u32(self.id);
        if let Some(after_ms) = after_ms {
            w.u32(after_ms);
        }
        w.str("default").none().u8(self.importance).str(self.title);
        w.some().str("Some text").u32(self.place);
        w.u8(self.lock_screen);
        w.finish()
    }
}

impl Notes {
    /// Main thread, before the launch ends.
    pub fn new() -> Notes {
        let driver = HalfDriver::new(Arc::new(NotificationsHalf::new()));
        let taps = driver.listen();
        Notes { driver, taps }
    }

    /// Whether a show is answered as shown. The answer comes a second after the post.
    pub fn shows(&self, content: &Content<'_>) -> bool {
        self.driver.call(SHOW, content.request(None)).answer() == Ok(vec![0])
    }

    /// Posts and does not wait for the answer.
    fn posts(&self, content: &Content<'_>) -> CallTicket {
        self.driver.call(SHOW, content.request(None))
    }

    fn schedules(&self, content: &Content<'_>, after_ms: u32) -> bool {
        let request = content.request(Some(after_ms));
        self.driver.call(SCHEDULE, request).answer() == Ok(vec![0])
    }

    /// Whether a clear succeeds. Prints how long it took.
    fn clears(&self) -> bool {
        let started = Instant::now();
        let is_done = self.driver.call(CLEAR, Vec::new()).answer() == Ok(Vec::new());
        println!(
            "       clear was answered after {} ms",
            started.elapsed().as_millis()
        );
        is_done
    }

    fn removes(&self, id: u32) -> bool {
        let request = id.to_le_bytes().to_vec();
        self.driver.call(REMOVE, request).answer() == Ok(Vec::new())
    }

    /// Whether `abilities` says that a tap is told.
    fn tells_taps(&self) -> bool {
        let abilities = self.driver.call(ABILITIES, Vec::new()).answer();
        println!("       abilities: {abilities:?}");
        abilities == Ok(vec![1, 0, 1, 1, 1, 1])
    }

    /// The id and the place of the newest tap since the last look.
    pub fn last_tap(&self) -> Option<(u32, u32)> {
        let event = self.taps.take().pop()?.payload;
        let number = |at| {
            let bytes = event.get(at..at + 4)?;
            Some(u32::from_le_bytes(bytes.try_into().ok()?))
        };
        Some((number(1)?, number(5)?))
    }

    /// Waits for the person, however long: `CallTicket::answer` has a shorter hang guard.
    fn is_allowed(&self) -> bool {
        let ticket = self.driver.call(REQUEST_ACCESS, Vec::new());
        loop {
            if let Some(answer) = ticket.try_answer() {
                return answer == Ok(vec![1]);
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Runs the steps of `case` and ends the process. What is on screen is the person's to judge.
pub fn run(case: &str, notes: Notes) {
    if case.is_empty() {
        taps::note_the_tap(&notes);
        std::process::exit(0);
    }
    let mut person = Person::new(case != "--behind");
    if case == "--tapped" {
        taps::read_the_tap(&mut person);
        end(notes, &person);
    }
    println!("DO: choose Allow in the dialog, if one shows.");
    let is_allowed = notes.is_allowed();
    person.note("notifications are allowed", is_allowed);
    if person.is_there() && !is_allowed {
        println!("Allow them in System Settings, Notifications, Notes Check, and run it again.");
        std::process::exit(NOT_ALLOWED);
    }
    person.come_to_front();
    match case {
        "--behind" => {
            person.does("DO: click a window of another app now, and leave it in front.");
            calls(&notes, &mut person);
        }
        "--taps" => tap_while_running(&notes, &mut person),
        "--after" => show_after_a_clear(&notes, &mut person),
        "--off" => turned_off_and_on(&notes, &mut person),
        "--schedule" => schedules(&notes, &mut person),
        "--leave" => return leave(&notes, &mut person),
        "--clean" => clean(&notes, &mut person),
        "--lock" => lock(&notes, &mut person),
        "--delegate" => own_delegate(&notes, &mut person),
        "--both" => both_plugins(&notes, &mut person),
        "--quit" => return quit(notes, person),
        "--tap" => {
            taps::leave_one(&notes, &mut person);
            std::process::exit(i32::from(!person.passed));
        }
        _ => calls(&notes, &mut person),
    }
    end(notes, &person);
}

/// Closes the half as a host does, and ends the process.
fn end(notes: Notes, person: &Person) -> ! {
    notes.driver.close();
    notes.driver.wait_for_hooks();
    let word = if person.passed { "passed" } else { "FAILED" };
    println!("notices: {word}");
    std::process::exit(i32::from(!person.passed));
}

fn calls(notes: &Notes, person: &mut Person) {
    let is_shown = notes.shows(&Content::new(1, "Step 1"));
    person.step("SEE a banner \"Step 1\" with \"Some text\"", is_shown);
    let is_shown = notes.shows(&Content::new(1, "Step 2"));
    person.step(
        "SEE a banner \"Step 2\". Notification Center (a click on the clock) has \"Step 2\" in \
         place of \"Step 1\"",
        is_shown,
    );
    let mut silent = Content::new(2, "Silent");
    silent.importance = SILENT;
    let is_shown = notes.shows(&silent);
    person.step(
        "SEE no banner. \"Silent\" is in Notification Center beside \"Step 2\"",
        is_shown,
    );
    let mut hidden = Content::new(3, "Hidden");
    hidden.lock_screen = HIDDEN;
    let is_shown = notes.shows(&hidden);
    person.step("SEE a banner \"Hidden\" with NO text", is_shown);
    let is_removed = notes.removes(1);
    person.step(
        "SEE no \"Step 2\" in Notification Center. \"Silent\" and \"Hidden\" are there still",
        is_removed,
    );
    let is_cleared = notes.clears();
    person.step("SEE nothing of this app in Notification Center", is_cleared);
    let show = notes.posts(&Content::new(4, "Must not stay"));
    let is_cleared = notes.clears() && notes.clears();
    let is_shown = show.answer() == Ok(vec![0]);
    person.step(
        "SEE nothing of this app: no \"Must not stay\" that remains after two seconds, in \
         Notification Center either",
        is_cleared && is_shown,
    );
    let has_page = notes.driver.call(OPEN_SETTINGS, Vec::new()).answer();
    person.note(
        "a Mac has no page of its own to open",
        has_page == Ok(vec![0]),
    );
}

/// A post right behind a clear, which has to stay, and one that takes the place of a scheduled one
/// at the moment its time comes.
fn show_after_a_clear(notes: &Notes, person: &mut Person) {
    let old = notes.posts(&Content::new(1, "Old text"));
    let is_cleared = notes.clears();
    let is_shown = notes.shows(&Content::new(1, "Locked"));
    let is_old_shown = old.answer() == Ok(vec![0]);
    person.step(
        "SEE \"Locked\" in Notification Center (a click on the clock), and no \"Old text\"",
        is_cleared && is_shown && is_old_shown,
    );
    let is_taken = notes.schedules(&Content::new(1, "Old text"), 2_000);
    thread::sleep(Duration::from_millis(2_000));
    let is_shown = notes.shows(&Content::new(1, "New text"));
    person.step(
        "SEE \"New text\" in Notification Center, and no \"Old text\"",
        is_taken && is_shown,
    );
    let is_cleared = notes.clears();
    person.step("SEE nothing of this app", is_cleared);
}

fn turned_off_and_on(notes: &Notes, person: &mut Person) {
    let is_shown = notes.shows(&Content::new(1, "Before"));
    person.step("SEE a banner \"Before\"", is_shown);
    person.does(
        "DO: in System Settings, Notifications, Notes Check: turn \"Allow notifications\" off.",
    );
    let request = Content::new(1, "Must not show").request(None);
    let answer = notes.driver.call(SHOW, request).answer();
    println!("       a show was answered {answer:?}");
    if person.is_there() {
        person.note("the app is told that they are off", answer == Ok(vec![1]));
    }
    let is_cleared = notes.clears();
    person.note("a clear succeeds while they are off", is_cleared);
    person.does("DO: turn \"Allow notifications\" on again.");
    person.step("SEE nothing of this app: no \"Before\"", is_cleared);
    let is_shown = notes.shows(&Content::new(1, "After"));
    person.step("SEE a banner \"After\"", is_shown);
    let is_cleared = notes.clears();
    person.step("SEE nothing of this app", is_cleared);
}

fn tap_while_running(notes: &Notes, person: &mut Person) {
    let is_told = notes.tells_taps();
    person.note("the app is told of taps", is_told);
    for (id, place) in [(0, 0), (23, 7)] {
        let mut content = Content::new(id, "Tap me");
        content.place = place;
        let is_shown = notes.shows(&content);
        person.note("it is posted", is_shown);
        person.does("DO: click the notification \"Tap me\", in Notification Center if it is gone.");
        let tap = notes.last_tap();
        println!("       the tap: {tap:?}");
        if person.is_there() {
            person.note(
                "the tap told its id and its place",
                tap == Some((id, place)),
            );
        }
    }
    let is_cleared = notes.clears();
    person.note("cleared", is_cleared);
}

fn schedules(notes: &Notes, person: &mut Person) {
    let is_taken = notes.schedules(&Content::new(1, "In five seconds"), 5_000);
    println!("       wait");
    thread::sleep(Duration::from_secs(6));
    person.step("SEE a banner \"In five seconds\"", is_taken);
    let is_taken = notes.schedules(&Content::new(2, "Must not come"), 5_000);
    let is_cleared = notes.clears();
    println!("       wait");
    thread::sleep(Duration::from_secs(6));
    person.step(
        "SEE nothing of this app: no \"Must not come\"",
        is_taken && is_cleared,
    );
    // The clear comes around the moment at which the time of the scheduled one comes.
    let mut is_right = true;
    for early_ms in [60_u32, 30, 10, 0] {
        for id in 0..4 {
            is_right &= notes.schedules(&Content::new(id, "Must not stay"), 2_000 - early_ms);
        }
        thread::sleep(Duration::from_millis(1_960));
        is_right &= notes.clears();
        thread::sleep(Duration::from_millis(1_500));
    }
    person.step(
        "SEE nothing of this app now: no \"Must not stay\", in Notification Center either. A \
         banner may have come up for a moment",
        is_right,
    );
}

/// An app that is killed with one on screen and one that is to come.
fn leave(notes: &Notes, person: &mut Person) {
    let is_shown = notes.shows(&Content::new(1, "Left on screen"));
    person.step("SEE a banner \"Left on screen\"", is_shown);
    let is_taken = notes.schedules(&Content::new(2, "Comes while closed"), 15_000)
        && notes.schedules(&Content::new(3, "Must never come"), 120_000);
    person.note("two are scheduled", is_taken);
    println!(
        "The app ends now, with no word to the half. SEE \"Comes while closed\" within 20 seconds."
    );
    std::process::exit(i32::from(!person.passed));
}

/// The run after it, of an app that starts locked: it clears.
fn clean(notes: &Notes, person: &mut Person) {
    person.step(
        "SEE \"Left on screen\" and \"Comes while closed\" in Notification Center",
        true,
    );
    let is_cleared = notes.clears();
    person.step("SEE nothing of this app in Notification Center", is_cleared);
    if person.is_there() {
        println!("       wait two minutes");
        thread::sleep(Duration::from_secs(125));
    }
    person.step("SEE no \"Must never come\"", true);
}

fn lock(notes: &Notes, person: &mut Person) {
    let mut hidden = Content::new(1, "Hidden");
    hidden.lock_screen = HIDDEN;
    let is_shown = notes.shows(&hidden) && notes.shows(&Content::new(2, "Shown"));
    person.does(
        "DO: note System Settings, Notifications, \"Show previews\". Lock the Mac \
         (Control-Command-Q), look, and unlock it. Run this once for each of its values.",
    );
    person.step(
        "It was so on the lock screen: no \"Some text\" under \"Hidden\", at any value. \"Shown\" \
         has it at Always, and not at When Unlocked or Never",
        is_shown,
    );
    let is_cleared = notes.clears();
    person.step("SEE neither of them", is_cleared);
}

fn own_delegate(notes: &Notes, person: &mut Person) {
    let is_told = notes.tells_taps();
    person.note("the app's own delegate turns the ability off", !is_told);
    let show = notes.posts(&Content::new(1, "Must not stay"));
    let is_cleared = notes.clears();
    let is_shown = show.answer() == Ok(vec![0]);
    person.step(
        "SEE nothing of this app: no \"Must not stay\" that remains after two seconds",
        is_cleared && is_shown,
    );
}

fn both_plugins(notes: &Notes, person: &mut Person) {
    let live = HalfDriver::new(Arc::new(LiveUpdateHalf::new()));
    let mut w = Writer::new();
    w.u32(1).str("Live").some().str("Some text").none();
    w.u8(0).none().u8(SHOWN).u32(120_000);
    let is_live = live.call(SHOW_LIVE, w.finish()).answer();
    let is_live = is_live.is_ok_and(|reply| reply.first() == Some(&0));
    let is_shown = notes.shows(&Content::new(1, "Notice"));
    person.step(
        "SEE \"Live\" and \"Notice\" in Notification Center",
        is_live && is_shown,
    );
    person.does("DO: click \"Live\".");
    let tap = notes.last_tap();
    person.note("a tap on the other plugin's tells nothing", tap.is_none());
    let is_shown = notes.shows(&Content::new(1, "Notice"));
    let is_cleared = notes.clears();
    person.step(
        "SEE no \"Notice\". \"Live\" is there still, unless the click took it",
        is_shown && is_cleared,
    );
    let is_shown = notes.shows(&Content::new(1, "Notice"));
    let is_ended = live.call(END_ALL, Vec::new()).answer() == Ok(Vec::new());
    person.step("SEE \"Notice\" and no \"Live\"", is_shown && is_ended);
    let is_cleared = notes.clears();
    person.step("SEE nothing of this app", is_cleared);
    live.close();
    live.wait_for_hooks();
}

/// A post, a lock and at once a quit, none of which waits for the one before. The app quits as the
/// Mac host does: it tells the half to close and ends.
fn quit(notes: Notes, mut person: Person) {
    let is_taken = notes.schedules(&Content::new(2, "Must not come"), 10_000);
    person.note("one is to come", is_taken);
    let _show = notes.posts(&Content::new(1, "Must not stay"));
    let _clear = notes.driver.call(CLEAR, Vec::new());
    println!(
        "The app quits now. SEE nothing of it, for 15 seconds, in Notification Center either."
    );
    app::quit(move || {
        notes.driver.close();
        notes.driver.wait_for_hooks();
    });
}
