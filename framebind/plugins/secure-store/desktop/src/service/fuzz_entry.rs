//! What the `keyring_answer` fuzz target runs: the readers of what a keyring answers, and of the
//! signals that end its prompt.

use std::collections::HashMap;
use std::num::NonZeroU32;

use framebind_plugin_secure_store::MAX_SECRET_BYTES;
use framebind_portal::fuzz_entry::{
    ERROR, ERROR_NAME, INTERFACE, Input, MEMBER, METHOD_RETURN, PATH, REPLY_SERIAL, SENDER, SIGNAL,
};
use zbus::message::Message;
use zbus::{OwnedObjectPath, OwnedVariant};

use super::items::{SearchAnswer, SecretAnswer};
use super::line::{Failure, is_answer, read};
use super::prompt::Watched;
use crate::service_rules::{CONTENT_TYPE, read_secret};

const OWNER: &str = ":1.5";
const PROMPT_PATH: &str = "/org/freedesktop/secrets/prompt/p1";
const BUS: &str = "org.freedesktop.DBus";
/// The number of the call that every answer here is for.
const CALL: NonZeroU32 = NonZeroU32::new(REPLY_SERIAL).expect("not 0");

/// The forms: the end of a prompt, the news of a program that left, a secret in the two ways to write
/// it, a property, the answers with paths alone, and the name of an error in the place of a body.
const SIGNATURES: [&str; 12] = [
    "bv", "sss", "(oayays)", "oayays", "v", "aoao", "aoo", "oo", "vo", "o", "s", "",
];

/// Reads `bytes` as each form of an answer that the half asks a keyring for, as an error, and as the
/// two signals of a prompt, as the first byte chooses. `fuzz/seed-bus-messages.sh` writes the seeds.
///
/// A secret that is read has 1 to `MAX_SECRET_BYTES` bytes. Only a prompt that says it was not
/// dismissed ended well, and only the bus says that the service left.
pub fn keyring_answer(bytes: &[u8]) {
    let Some(input) = Input::new(bytes, &SIGNATURES) else {
        return;
    };
    if SIGNATURES[input.shape].is_empty() {
        return read_error(&input);
    }
    if let Some(message) = input.message(METHOD_RETURN, &[(SENDER, OWNER)]) {
        assert!(is_answer(&message, CALL, OWNER) && !is_answer(&message, CALL, ":1.6"));
        read_answer(&message);
    }
    read_signals(&input);
}

/// An error of the service's or of the bus's in its place, and one of another program's.
fn read_error(input: &Input<'_>) {
    let Ok(name) = std::str::from_utf8(input.body) else {
        return;
    };
    let nothing = [SIGNATURES.len() as u8 - 1];
    let no_body = Input::new(&nothing, &SIGNATURES).expect("one byte");
    for (sender, is_ours) in [(OWNER, true), (BUS, true), (":1.6", false)] {
        let fields = [(ERROR_NAME, name), (SENDER, sender)];
        let Some(message) = no_body.message(ERROR, &fields) else {
            return;
        };
        assert_eq!(is_answer(&message, CALL, OWNER), is_ours);
        // What only the user, a clock or the half itself can say comes from no error.
        let failure = Failure::of_error(&message, OWNER);
        assert!(!matches!(
            failure,
            Failure::Refused | Failure::Cancelled | Failure::TimedOut | Failure::Damaged
        ));
        assert_eq!(Failure::of_error(&message, BUS), Failure::Gone);
    }
}

/// Each form as `items`, `link` and `unlock` read it.
fn read_answer(message: &Message) {
    let body = message.body();
    if let Ok((_, parameters, value, content_type)) = read::<SecretAnswer<'_>>(&body) {
        match read_secret(parameters, value, content_type) {
            Ok(secret) => {
                assert!(parameters.is_empty());
                assert!((1..=MAX_SECRET_BYTES).contains(&value.len()));
                assert_eq!(secret.expose(), value);
            }
            Err(_) if parameters.is_empty() && content_type == CONTENT_TYPE => {
                assert!(value.is_empty() || value.len() > MAX_SECRET_BYTES);
            }
            Err(_) => {}
        }
    }
    let _ = read::<SearchAnswer>(&body);
    let _ = read::<(Vec<OwnedObjectPath>, OwnedObjectPath)>(&body);
    let _ = read::<(OwnedObjectPath, OwnedObjectPath)>(&body);
    let _ = read::<(OwnedVariant, OwnedObjectPath)>(&body);
    let _ = read::<OwnedObjectPath>(&body);
    let _ = read::<String>(&body);
    let property = || read::<OwnedVariant>(&body).ok();
    let _ = property().map(Vec::<OwnedObjectPath>::try_from);
    let _ = property().map(bool::try_from);
    let _ = property().map(u64::try_from);
    let _ = property().map(HashMap::<String, String>::try_from);
}

fn read_signals(input: &Input<'_>) {
    let completed = [
        (PATH, PROMPT_PATH),
        (INTERFACE, "org.freedesktop.Secret.Prompt"),
        (MEMBER, "Completed"),
    ];
    let owner_changed = [
        (PATH, "/org/freedesktop/DBus"),
        (INTERFACE, BUS),
        (MEMBER, "NameOwnerChanged"),
    ];
    let end_by = |signal: [(u8, &str); 3], sender: &str| {
        let [path, interface, member] = signal;
        let message = input.message(SIGNAL, &[path, interface, member, (SENDER, sender)])?;
        let prompt = OwnedObjectPath::try_from(PROMPT_PATH).expect("a path");
        let mut watched = Watched::new(OWNER, &prompt);
        watched.see(&message);
        watched.take_end()
    };
    let is_dismissed = input.number_at(0);
    match end_by(completed, OWNER) {
        Some(Ok(_)) => assert_eq!((input.shape, is_dismissed), (0, Some(0))),
        Some(Err(Failure::Refused)) => assert_eq!((input.shape, is_dismissed), (0, Some(1))),
        Some(Err(failure)) => assert_eq!(failure, Failure::Unavailable),
        // `zbus` refused the message.
        None => {}
    }
    match end_by(owner_changed, BUS) {
        Some(Err(Failure::Unavailable)) => assert_eq!(input.shape, 1),
        Some(_) => panic!("the news of the bus is no answer of the prompt's"),
        None => {}
    }
    // Another program's, whatever it says.
    assert!(end_by(completed, ":1.6").is_none());
    assert!(end_by(owner_changed, OWNER).is_none());
}
