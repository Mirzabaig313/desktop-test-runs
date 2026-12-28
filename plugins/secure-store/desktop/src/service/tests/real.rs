//! Steps on a keyring, told in a line of text: how a script has this crate work on a real one.
//! `tests/real-keyrings/` has the script and the container; the steps are tried here over the fake.

use std::sync::Arc;
use std::time::{Duration, Instant};

use framebind_core::plugin::PluginError;
use framebind_plugin_secure_store::platform::testing::Bench;
use framebind_plugin_secure_store::platform::{ErrorCode, SecretKeeper};

use super::fake::{FakeKeyring, Ring};
use super::fixture::TestBus;
use super::{ANY, APP, Bounds, ServiceKeeper, app, driver, get, link, put, unlock, unlock_answer};
use crate::service::link::Link;

/// Holds the steps, split by `;`.
const STEPS: &str = "FRAMEBIND_REAL_KEYRING";

/// How long a person has to answer a window.
const BY_HAND: Duration = Duration::from_secs(180);

/// The bytes that a step names: `every` byte there is, a `reference` as KeePassXC reads one in a
/// text, `0:<word>` and `255:<word>` for a word behind that byte, else the word itself.
fn bytes(word: &str) -> Vec<u8> {
    match word {
        "every" => (0..=255).collect(),
        "reference" => b"{REF:P@I:46C9B1FFBD4ABC4BBB260C6190BAD20C}".to_vec(),
        word => match word.split_once(':') {
            Some(("0", rest)) => [&[0], rest.as_bytes()].concat(),
            Some(("255", rest)) => [&[255], rest.as_bytes()].concat(),
            _ => word.into(),
        },
    }
}

fn word<T>(answer: Result<T, ErrorCode>, say: impl FnOnce(T) -> String) -> String {
    match answer {
        Ok(value) => say(value),
        Err(code) => format!("{code:?}"),
    }
}

/// `ok`, or the name of the code.
fn unlock_by_hand(link: &Arc<Link>) -> String {
    let codes = [
        ErrorCode::Refused,
        ErrorCode::Locked,
        ErrorCode::Unavailable,
        ErrorCode::TimedOut,
    ];
    let name = |error| {
        let known = codes
            .into_iter()
            .find(|code| error == PluginError::from(*code));
        known.map_or_else(|| "other".to_owned(), |code| format!("{code:?}"))
    };
    let bounds = Bounds::OF_THE_SYSTEM;
    let driver = driver(ServiceKeeper::over(app(APP), link, bounds));
    let ticket = unlock(&driver);
    let begun = Instant::now();
    loop {
        if let Some(answer) = ticket.try_answer() {
            return match answer {
                Ok(_) => "ok".to_owned(),
                Err(error) => name(error),
            };
        }
        assert!(begun.elapsed() < BY_HAND, "nobody answers the window");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Runs `steps`, each `<call> <name> <bytes> <answer>` with what the call takes, and checks every
/// answer. Several answers that are right are split by `|`, and `any` takes every one.
fn run(steps: &str, link: &Arc<Link>) {
    let keeper = ServiceKeeper::over(app(APP), link, Bounds::OF_THE_SYSTEM);
    let ok = |()| "ok".to_owned();
    for step in steps
        .split(';')
        .map(str::trim)
        .filter(|step| !step.is_empty())
    {
        let words: Vec<_> = step.split_whitespace().collect();
        let (told, expected) = match words[..] {
            ["put", name, what, expected] => (word(put(&keeper, name, &bytes(what)), ok), expected),
            ["get", name, what, expected] => {
                let say = |found: Option<Vec<u8>>| match found {
                    Some(found) if found == bytes(what) => "found".to_owned(),
                    Some(found) => format!("other({})", found.len()),
                    None => "none".to_owned(),
                };
                (word(get(&keeper, name), say), expected)
            }
            ["delete", name, expected] => (
                word(keeper.delete(name), |found| found.to_string()),
                expected,
            ),
            ["clear", expected] => (word(keeper.clear(), ok), expected),
            ["count", expected] => (word(keeper.count(), |count| count.to_string()), expected),
            ["unlock", expected] => (unlock_by_hand(link), expected),
            // Reads in a loop while something happens to the keyring: each answer has to be one of
            // those expected.
            ["loop", name, what, seconds, expected] => {
                let begun = Instant::now();
                let time = Duration::from_secs(seconds.parse().expect("a number"));
                while begun.elapsed() < time {
                    run(&format!("get {name} {what} {expected}"), link);
                }
                continue;
            }
            // For a person to do something meanwhile.
            ["pause", seconds] => {
                let seconds = seconds.parse().expect("a number");
                std::thread::sleep(Duration::from_secs(seconds));
                continue;
            }
            _ => panic!("no such step: {step}"),
        };
        let is_right = expected.split('|').any(|one| one == told || one == "any");
        assert!(is_right, "`{step}` was answered `{told}`");
    }
}

#[test]
#[ignore = "works on the session's own keyring when FRAMEBIND_REAL_KEYRING holds its steps"]
fn a_real_keyring_does_as_told() {
    if let Ok(steps) = std::env::var(STEPS) {
        run(&steps, &Link::of_the_process());
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn the_steps_are_carried_out() {
    let bus = TestBus::start();
    let keyring = FakeKeyring::serve(&bus.address, Ring::gnome(), &Bench::new());
    let link = link(&bus);
    run(
        "unlock ok; get a every none; put a every ok; get a every found; get a x other(256)
         ; count 1; loop a every 1 found; delete a true; delete a false; put a reference ok
         ; clear ok; get a every none|Locked;",
        &link,
    );
    keyring.with(|ring| ring.lock_all(true));
    run(
        "get a every Locked; clear Locked; put a every any; pause 0",
        &link,
    );
    let wrong = std::panic::catch_unwind(|| run("get a every found", &link));
    assert!(wrong.is_err(), "a wrong answer fails the run");
    assert!(
        ServiceKeeper::over(app(APP), &link, Bounds::OF_THE_SYSTEM)
            .get("a", ANY)
            .is_err()
    );
    let driver = driver(ServiceKeeper::over(app(APP), &link, Bounds::OF_THE_SYSTEM));
    assert_eq!(unlock_answer(&unlock(&driver)), Ok(()));
}
