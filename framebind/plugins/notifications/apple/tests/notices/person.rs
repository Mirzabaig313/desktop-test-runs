//! The person at the keyboard: what they are asked, and what they answer.

use std::io::{IsTerminal, Write, stdin, stdout};
use std::thread;
use std::time::Duration;

use super::app;

/// How long a step has to show, or to go, before the person is asked: longer than the second after
/// which a removal is made once more.
const SETTLED: Duration = Duration::from_secs(3);

/// A run of the check app: whether the half answered right so far, and whether the person saw what
/// they should. With no terminal nobody is asked, and the answers of the half alone count.
pub struct Person {
    pub passed: bool,
    is_there: bool,
    /// The app is to be the one in front.
    is_in_front: bool,
}

impl Person {
    pub fn new(is_in_front: bool) -> Person {
        Person {
            passed: true,
            is_there: stdin().is_terminal(),
            is_in_front,
        }
    }

    pub fn is_there(&self) -> bool {
        self.is_there
    }

    /// Notes whether the half answered right, and prints `see`.
    pub fn note(&mut self, see: &str, is_right: bool) {
        println!("{}: {see}", if is_right { "ok   " } else { "WRONG" });
        self.passed &= is_right;
    }

    /// Notes the same, and asks what the person saw.
    pub fn step(&mut self, see: &str, is_right: bool) {
        self.note(see, is_right);
        if !self.is_there {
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

    /// Prints what the person does, and waits until it is done.
    pub fn does(&self, request: &str) {
        println!("{request}");
        if self.is_there {
            answer("       Press Return when it is done: ");
            self.come_to_front();
        }
    }

    /// The answer was typed in another app's window.
    pub fn come_to_front(&self) {
        if self.is_there && self.is_in_front {
            app::come_to_front();
            println!("       in front: {}", app::is_in_front());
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
