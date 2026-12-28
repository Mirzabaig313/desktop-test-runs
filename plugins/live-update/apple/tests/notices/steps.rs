//! What the person does and must see, case by case, on a thread of its own.

use std::io::{Write, stdin, stdout};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use framebind_core::plugin::Writer;
use framebind_plugin_live_update::platform::{END, END_ALL, REQUEST_NOTIFICATIONS, SHOW};
use framebind_plugin_live_update_apple::LiveUpdateHalf;
use framebind_test::plugin::half::HalfDriver;

use super::app;

/// How long the person has for a step.
const LOOK: Duration = Duration::from_secs(8);
/// How long a step has to show, or to go, before the person is asked: longer than the second after
/// which an end is made once more.
const SETTLED: Duration = Duration::from_secs(3);
/// Long enough to lock the Mac, look, and come back.
const LOCKED: Duration = Duration::from_secs(60);

/// The exit code of a run that asks and may not post.
const NOT_ALLOWED: i32 = 2;

const HIDDEN: u8 = 0;
const SHOWN: u8 = 2;

/// A run of the check app: the half, and whether it answered right so far and the person saw what
/// they should.
struct Check {
    driver: HalfDriver,
    passed: bool,
    /// Asks the person after each step what they saw, and waits for the answer.
    asks: bool,
    /// The app is to be the one in front.
    is_in_front: bool,
}

/// Runs the steps of `case` and ends the process. What is on screen is the person's to judge.
pub fn run(case: &str, asks: bool) {
    let mut check = Check {
        driver: HalfDriver::new(Arc::new(LiveUpdateHalf::new())),
        passed: true,
        asks,
        is_in_front: case != "--behind",
    };
    if case == "--clean" {
        // Before the first call, which removes what an earlier run left.
        check.step(
            "SEE \"Left by the old version\" in Notification Center (a click on the clock)",
            true,
        );
    }
    println!("DO: choose Allow in the dialog, if one shows.");
    let is_allowed = check.is_allowed();
    check.note("notifications are allowed", is_allowed);
    if !check.asks {
        thread::sleep(LOOK);
    } else if is_allowed {
        check.come_to_front();
    } else {
        println!(
            "Allow them in System Settings, Notifications, Live Update Check, and run it again."
        );
        std::process::exit(NOT_ALLOWED);
    }
    match case {
        "--lock" => check.lock(),
        "--quit" => return check.quit(),
        "--leave" => check.leave(),
        "--clean" | "--sweep" => check.step(
            "SEE nothing of this app, in Notification Center either",
            true,
        ),
        "--behind" => {
            check.wait_for(
                "DO: click a window of another app now, and leave it in front.",
                LOOK,
            );
            check.calls();
        }
        "--delegate" => {
            check.end_right_after_a_post();
            check.end_twice_after_a_post();
        }
        "--alerts" => check.alerts(),
        _ => check.calls(),
    }
    check.driver.close();
    check.driver.wait_for_hooks();
    println!(
        "notices: {}",
        if check.passed { "passed" } else { "FAILED" }
    );
    std::process::exit(i32::from(!check.passed));
}

impl Check {
    /// Notes whether the half answered right, and prints `see`.
    fn note(&mut self, see: &str, is_right: bool) {
        println!("{}: {see}", if is_right { "ok   " } else { "WRONG" });
        self.passed &= is_right;
    }

    /// Notes the same, and leaves the person time or asks what they saw.
    fn step(&mut self, see: &str, is_right: bool) {
        self.note(see, is_right);
        if !self.asks {
            thread::sleep(LOOK);
            return;
        }
        thread::sleep(SETTLED);
        let is_seen = loop {
            match answer("       Is it so? y or n: ").as_str() {
                "y" => break true,
                "n" => break false,
                _ => {}
            }
        };
        println!("       seen: {}", if is_seen { "yes" } else { "NO" });
        self.passed &= is_seen;
        self.come_to_front();
    }

    /// Prints what the person does, and gives them `time`, or as long as they need.
    fn wait_for(&self, request: &str, time: Duration) {
        println!("{request}");
        if self.asks {
            answer("       Press Return when it is done: ");
            self.come_to_front();
        } else {
            thread::sleep(time);
        }
    }

    /// The answer was typed in another app's window.
    fn come_to_front(&self) {
        if self.is_in_front {
            app::come_to_front();
            println!("       in front: {}", app::is_in_front());
        }
    }

    fn calls(&mut self) {
        let shown = self.shows(1, "Step 1", SHOWN);
        self.step("SEE a banner \"Step 1\" with \"Some text\"", shown);
        let shown = self.shows(1, "Step 2", SHOWN);
        self.step(
            "SEE no new banner. Notification Center has \"Step 2\" in place of \"Step 1\"",
            shown,
        );
        let ended = self.ends("end", END, 1_u32.to_le_bytes().to_vec());
        self.step("SEE no \"Step 2\", in Notification Center either", ended);
        let shown = self.shows(2, "Hidden", HIDDEN);
        self.step("SEE a banner \"Hidden\" with NO text", shown);
        self.end_right_after_a_post();
        self.end_twice_after_a_post();
    }

    /// An end and at once the app's lock, while a post is on its way.
    fn end_twice_after_a_post(&mut self) {
        let show = self
            .driver
            .call(SHOW, content(4, "Must not come back", SHOWN));
        let ended = self.ends("end", END, 4_u32.to_le_bytes().to_vec());
        let all_ended = self.ends_all();
        let shown = show.answer().is_ok();
        self.step(
            "SEE nothing of this app: no \"Must not come back\" that remains after two seconds, \
             and nothing in Notification Center",
            ended && all_ended && shown,
        );
    }

    /// An app that an update, or a crash, ended with a live update on screen: no half is closed.
    fn leave(&mut self) {
        let shown = self.shows(1, "Left by the old version", SHOWN);
        self.step("SEE a banner \"Left by the old version\"", shown);
        println!("The app ends now, with no word to the half.");
        std::process::exit(i32::from(!self.passed));
    }

    /// The app's lock while a post is on its way.
    fn end_right_after_a_post(&mut self) {
        let show = self.driver.call(SHOW, content(3, "Must not stay", SHOWN));
        let ended = self.ends_all();
        let shown = show.answer().is_ok();
        self.step(
            "SEE nothing of this app: no banner \"Must not stay\" that remains after two \
             seconds, and nothing in Notification Center",
            ended && shown,
        );
    }

    fn lock(&mut self) {
        println!(
            "DO: note System Settings, Notifications, \"Show previews\". Lock the Mac within the \
             next minute (Control-Command-Q), look, and unlock it. Run this once for each of its \
             three values."
        );
        let shown = self.shows(1, "Hidden", HIDDEN) && self.shows(2, "Shown", SHOWN);
        self.step(
            "SEE on the lock screen no \"Some text\" under \"Hidden\", at any value. \"Shown\" has it \
             at Always, and not at When Unlocked or Never",
            shown,
        );
        if !self.asks {
            thread::sleep(LOCKED);
        }
        let ended = self.ends_all();
        self.step("SEE neither of them", ended);
    }

    /// A quit as the Mac host makes one: it tells the half to close, waits for nothing, and ends.
    fn quit(mut self) {
        let shown = self.shows(1, "Left by a quit", SHOWN);
        self.step("SEE a banner \"Left by a quit\"", shown);
        println!(
            "The app quits now. SEE whether \"Left by a quit\" stays in Notification Center: it \
             can. DO: run again with no argument. SEE it go as that run's first step prints."
        );
        let driver = self.driver;
        app::quit(move || driver.close());
    }

    fn alerts(&mut self) {
        self.wait_for(
            "DO: in System Settings, Notifications, Live Update Check: choose Persistent, and turn \
             \"Show in Notification Center\" off, within 30 seconds if you are not asked.",
            Duration::from_secs(30),
        );
        let shown = self.shows(1, "An alert", SHOWN);
        self.step("SEE an alert \"An alert\" that stays", shown);
        let ended = self.ends("end", END, 1_u32.to_le_bytes().to_vec());
        self.step(
            "SEE the alert go within two seconds. Write down whether it does: it is not known",
            ended,
        );
        let ended = self.ends_all();
        self.step("SEE no alert. DO: undo the two settings", ended);
    }

    /// Whether a show is answered as shown. The answer comes a second after the post.
    fn shows(&self, id: u32, title: &str, lock_screen: u8) -> bool {
        let show = self.driver.call(SHOW, content(id, title, lock_screen));
        show.answer().is_ok_and(|reply| reply.first() == Some(&0))
    }

    fn ends_all(&self) -> bool {
        self.ends("end_all", END_ALL, Vec::new())
    }

    /// Whether an end succeeds. Prints how long it took.
    fn ends(&self, name: &str, method: u32, payload: Vec<u8>) -> bool {
        let started = Instant::now();
        let is_done = self.driver.call(method, payload).answer() == Ok(Vec::new());
        println!(
            "       {name} was answered after {} ms",
            started.elapsed().as_millis()
        );
        is_done
    }

    /// Waits for the person, however long: `CallTicket::answer` has a shorter hang guard.
    fn is_allowed(&self) -> bool {
        let ticket = self.driver.call(REQUEST_NOTIFICATIONS, Vec::new());
        loop {
            if let Some(answer) = ticket.try_answer() {
                return answer.is_ok_and(|reply| reply.first() == Some(&1));
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

/// What the person types after `question`, up to Return. With nobody there the process ends.
fn answer(question: &str) -> String {
    print!("{question}");
    let mut line = String::new();
    if stdout().flush().is_err() || !matches!(stdin().read_line(&mut line), Ok(1..)) {
        println!("nobody answers");
        std::process::exit(1);
    }
    line.trim().to_lowercase()
}

fn content(id: u32, title: &str, lock_screen: u8) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(id).str(title).some().str("Some text").none();
    w.u8(0).none();
    w.u8(lock_screen).u32(120_000);
    w.finish()
}
