//! The tap that starts the app. The system starts the bundle with no word and no terminal, so what
//! it hears goes to a file, which the case `--tapped` reads and deletes.

use std::path::PathBuf;
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use super::person::Person;
use super::steps::{Content, Notes};

/// The id and the place that the case `--tap` posts.
const ID: u32 = 5;
const PLACE: u32 = 4_200_000_000;

/// How long the started app waits for its tap.
const WAIT: Duration = Duration::from_secs(15);

fn file() -> PathBuf {
    let home = env::var_os("HOME").expect("a user's session");
    PathBuf::from(home).join("Library/Caches/dev.framebind.notes-check.txt")
}

/// Posts one, and ends with no word to the half, as a kill does.
pub fn leave_one(notes: &Notes, person: &mut Person) {
    let _ = fs::remove_file(file());
    let mut content = Content::new(ID, "Tap me");
    content.place = PLACE;
    let is_shown = notes.shows(&content);
    person.step("SEE a banner \"Tap me\"", is_shown);
    println!("The app ends now. DO: click \"Tap me\" in Notification Center.");
}

/// The app that a tap started.
pub fn note_the_tap(notes: &Notes) {
    let started = Instant::now();
    let tap = loop {
        if let Some(tap) = notes.last_tap() {
            break format!("{} {}", tap.0, tap.1);
        }
        if started.elapsed() > WAIT {
            break "no tap came".to_owned();
        }
        thread::sleep(Duration::from_millis(50));
    };
    let _ = fs::write(file(), tap);
}

/// What the app that the tap started noted.
pub fn read_the_tap(person: &mut Person) {
    let noted = fs::read_to_string(file()).unwrap_or_else(|_| "no app was started".to_owned());
    println!("       the started app noted: {noted}");
    person.note(
        "the tap that started the app told its id and its place",
        noted == format!("{ID} {PLACE}"),
    );
    let _ = fs::remove_file(file());
}
