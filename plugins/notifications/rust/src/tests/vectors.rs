//! Checks `plugins/notifications/wire-vectors.txt` against this crate. The requests are written by
//! `wire` and read by `platform::request`; the replies and the event are written by
//! `platform::reply` and read by `wire`.

use framebind_core::plugin::{PermissionState, PluginError};
use framebind_test::wire_vectors::{Vector, hex_field, pairs, sections, text_field};

use crate::platform::request::{Post, Refusal, read_empty, read_remove, read_schedule, read_show};
use crate::platform::{PostAnswer, reply};
use crate::posted::{PostedChannel, PostedLockScreen, PostedNotification};
use crate::{
    Abilities, ContentError, Field, Importance, MAX_MESSAGE_BYTES, NotificationError, Place, Tap,
    wire,
};

use super::id;

const VECTORS: &str = include_str!("../../../wire-vectors.txt");

/// The requests with no payload.
const EMPTY_REQUESTS: [&str; 5] = [
    "clear",
    "access",
    "request-access",
    "open-settings",
    "abilities",
];

fn valid() -> Vec<Vector<'static>> {
    sections(VECTORS).expect("three parts a line").0
}

fn invalid() -> Vec<Vector<'static>> {
    sections(VECTORS).expect("three parts a line").1
}

/// The payload of every request line in the invalid section, with its method.
pub(crate) fn invalid_requests() -> Vec<(u32, Vec<u8>)> {
    let requests = invalid().into_iter().filter(|v| !is_from_half(v));
    let method = |v: &Vector| match v.name {
        "show" => wire::SHOW,
        "schedule" => wire::SCHEDULE,
        "remove" => wire::REMOVE,
        "clear" => wire::CLEAR,
        "access" => wire::ACCESS,
        "request-access" => wire::REQUEST_ACCESS,
        "open-settings" => wire::OPEN_SETTINGS,
        "abilities" => wire::ABILITIES,
        other => panic!("a request: {other}"),
    };
    requests.map(|v| (method(&v), bytes(&v))).collect()
}

fn bytes(v: &Vector) -> Vec<u8> {
    hex_field(v.hex).unwrap_or_else(|e| panic!("{e}: {}", v.line))
}

fn is_from_half(v: &Vector) -> bool {
    v.name.ends_with("-reply") || v.name == "tapped"
}

/// The fields of a line by their names. Each one read is taken, so `finish` finds a stray one.
struct Fields<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Fields<'a> {
    fn of(v: &Vector<'a>) -> Fields<'a> {
        Fields(pairs(v.fields).unwrap_or_else(|e| panic!("{e}: {}", v.line)))
    }

    fn take(&mut self, key: &str) -> Option<&'a str> {
        let at = self.0.iter().position(|(k, _)| *k == key)?;
        Some(self.0.remove(at).1)
    }

    fn number(&mut self, key: &str) -> Option<u32> {
        self.take(key).map(|n| n.parse().expect("a number"))
    }

    fn flag(&mut self, key: &str) -> bool {
        match self.take(key) {
            Some("true") => true,
            Some("false") => false,
            other => panic!("{key}: {other:?}"),
        }
    }

    fn finish(self) {
        assert!(self.0.is_empty(), "stray fields: {:?}", self.0);
    }
}

fn expand(text: &str) -> String {
    text_field(text).expect("a text field")
}

/// What a valid show or schedule line describes, its texts owned.
struct Described {
    number: u32,
    after_ms: Option<u32>,
    channel: String,
    name: Option<String>,
    importance: Importance,
    title: String,
    text: Option<String>,
    place: u32,
    is_shown: bool,
    /// `Some` for `unless-hidden`.
    unless_hidden: Option<Option<String>>,
}

impl Described {
    fn of(v: &Vector) -> Described {
        let mut f = Fields::of(v);
        let lock = f.take("lock").unwrap_or("hidden");
        let (mode, public_title) = match lock.split_once(':') {
            Some((mode, title)) => (mode, Some(expand(title))),
            None => (lock, None),
        };
        let described = Described {
            number: f.number("id").expect("an id"),
            after_ms: f.number("after"),
            channel: expand(f.take("channel").unwrap_or("default")),
            name: f.take("name").map(expand),
            importance: match f.take("importance").unwrap_or("normal") {
                "silent" => Importance::Silent,
                "normal" => Importance::Normal,
                "urgent" => Importance::Urgent,
                other => panic!("an importance: {other}"),
            },
            title: expand(f.take("title").expect("a title")),
            text: f.take("text").map(expand),
            place: f.number("place").unwrap_or(0),
            is_shown: mode == "shown",
            unless_hidden: (mode == "unless-hidden").then_some(public_title),
        };
        assert!(
            ["hidden", "shown", "unless-hidden"].contains(&mode),
            "{mode}"
        );
        f.finish();
        described
    }

    fn post(&self) -> Post<'_> {
        Post {
            id: id(self.number),
            after_ms: self.after_ms,
            notification: PostedNotification {
                channel: PostedChannel {
                    id: &self.channel,
                    name: self.name.as_deref(),
                    importance: self.importance,
                },
                title: &self.title,
                text: self.text.as_deref(),
                place: Place::new(self.place),
                lock_screen: match &self.unless_hidden {
                    Some(public_title) => PostedLockScreen::ShownUnlessUserHidesContent {
                        public_title: public_title.as_deref(),
                    },
                    None if self.is_shown => PostedLockScreen::Shown,
                    None => PostedLockScreen::Hidden,
                },
            },
        }
    }
}

#[test]
fn every_request_line_is_written_and_read() {
    let mut count = 0;
    for v in valid().iter().filter(|v| !is_from_half(v)) {
        count += 1;
        let hex = bytes(v);
        assert!(hex.len() <= MAX_MESSAGE_BYTES, "{}", v.line);
        match v.name {
            "show" => {
                let described = Described::of(v);
                let post = described.post();
                let written = wire::show(post.id, &post.notification).finish();
                assert_eq!(written, hex, "{}", v.line);
                assert_eq!(read_show(&hex), Ok(post), "{}", v.line);
            }
            "schedule" => {
                let described = Described::of(v);
                let post = described.post();
                let after_ms = post.after_ms.expect("a schedule has a delay");
                let written = wire::schedule(post.id, after_ms, &post.notification).finish();
                assert_eq!(written, hex, "{}", v.line);
                assert_eq!(read_schedule(&hex), Ok(post), "{}", v.line);
            }
            "remove" => {
                let number = Fields::of(v).number("id").expect("an id");
                assert_eq!(wire::remove(id(number)), hex, "{}", v.line);
                assert_eq!(read_remove(&hex), Ok(id(number)), "{}", v.line);
            }
            name => {
                assert!(EMPTY_REQUESTS.contains(&name), "{name}");
                assert_eq!((v.fields, read_empty(&hex)), ("-", Ok(())), "{}", v.line);
            }
        }
    }
    assert_eq!(count, 21, "every request line is read");
}

#[test]
fn the_largest_request_is_under_600_bytes() {
    let largest = valid().iter().map(|v| bytes(v).len()).max();
    assert_eq!(largest, Some(550));
}

/// The refusal an invalid line of a request names.
fn refusal(reason: &str) -> Refusal {
    let Some((rule, field)) = reason.split_once(':') else {
        return match reason {
            "BadMessage" => Refusal::BadMessage,
            "BadId" => Refusal::BadId,
            "BadDelay" => Refusal::BadDelay,
            other => panic!("a refusal: {other}"),
        };
    };
    let field = match field {
        "channel-id" => Field::ChannelId,
        "channel-name" => Field::ChannelName,
        "title" => Field::Title,
        "text" => Field::Text,
        "public-title" => Field::PublicTitle,
        other => panic!("a field: {other}"),
    };
    Refusal::Content(match rule {
        "Empty" => ContentError::Empty(field),
        "TooLong" => ContentError::TooLong(field),
        "BadCharacter" => ContentError::BadCharacter(field),
        other => panic!("a rule: {other}"),
    })
}

#[test]
fn every_invalid_request_is_refused() {
    let mut count = 0;
    for v in invalid().iter().filter(|v| !is_from_half(v)) {
        count += 1;
        let hex = bytes(v);
        let refused = match v.name {
            "show" => read_show(&hex).err(),
            "schedule" => read_schedule(&hex).err(),
            "remove" => read_remove(&hex).err(),
            name => {
                assert!(EMPTY_REQUESTS.contains(&name), "{name}");
                read_empty(&hex).err()
            }
        };
        assert_eq!(refused, Some(refusal(v.reason)), "{}", v.line);
    }
    assert_eq!(count, 86, "every invalid request is read");
}

/// The outcome a line of a show's or a schedule's reply describes.
fn outcome(v: &Vector) -> Result<(), NotificationError> {
    match Fields::of(v).take("outcome") {
        Some("done") => Ok(()),
        Some("notifications-off") => Err(NotificationError::NotificationsOff),
        Some("channel-off") => Err(NotificationError::ChannelOff),
        Some("not-on-this-system") => Err(NotificationError::NotOnThisSystem),
        other => panic!("an outcome: {other:?}"),
    }
}

/// The reply that the engine writes for the same outcome.
fn written_outcome(v: &Vector) -> Vec<u8> {
    reply::post_reply(match outcome(v) {
        Ok(()) => PostAnswer::Taken,
        Err(NotificationError::NotificationsOff) => PostAnswer::NotificationsOff,
        Err(NotificationError::ChannelOff) => PostAnswer::ChannelOff,
        Err(_) => return reply::not_on_this_system_reply(),
    })
}

fn state(v: &Vector) -> PermissionState {
    match Fields::of(v).take("state") {
        Some("granted") => PermissionState::Granted,
        Some("denied") => PermissionState::Denied,
        Some("blocked") => PermissionState::Blocked,
        Some("not-declared") => PermissionState::NotDeclared,
        other => panic!("a state: {other:?}"),
    }
}

fn described_abilities(v: &Vector) -> Abilities {
    let mut f = Fields::of(v);
    let abilities = Abilities {
        hides_on_lock_screen: f.flag("hides_on_lock_screen"),
        schedules_while_closed: f.flag("schedules_while_closed"),
        tells_place_of_tap: f.flag("tells_place_of_tap"),
        reports_when_off: f.flag("reports_when_off"),
        asks_permission: f.flag("asks_permission"),
    };
    f.finish();
    abilities
}

#[test]
fn every_reply_and_event_line_is_written_and_read() {
    let mut count = 0;
    for v in valid().iter().filter(|v| is_from_half(v)) {
        count += 1;
        let (hex, line) = (bytes(v), v.line);
        match v.name {
            "show-reply" => {
                assert_eq!(wire::show_reply(&hex), outcome(v), "{line}");
                assert_eq!(written_outcome(v), hex, "{line}");
            }
            "schedule-reply" => {
                assert_eq!(wire::schedule_reply(&hex), outcome(v), "{line}");
                assert_eq!(written_outcome(v), hex, "{line}");
            }
            "remove-reply" | "clear-reply" => {
                assert_eq!(reply::empty_reply(), hex, "{line}");
                assert_eq!((v.fields, wire::empty_reply(&hex)), ("-", Ok(())), "{line}");
            }
            "access-reply" | "request-access-reply" => {
                assert_eq!(wire::access_reply(&hex), Ok(state(v)), "{line}");
                assert_eq!(reply::access_reply(state(v)), hex, "{line}");
            }
            "open-settings-reply" => {
                let opened = Fields::of(v).flag("opened");
                assert_eq!(wire::opened_reply(&hex), Ok(opened), "{line}");
                assert_eq!(reply::opened_reply(opened), hex, "{line}");
            }
            "abilities-reply" => {
                let abilities = described_abilities(v);
                assert_eq!(wire::abilities_reply(&hex), Ok(abilities), "{line}");
                assert_eq!(reply::abilities_reply(abilities), hex, "{line}");
            }
            "tapped" => {
                let mut f = Fields::of(v);
                let number = f.number("id").expect("an id");
                let place = Place::new(f.number("place").expect("a place"));
                f.finish();
                let tap = Tap::new(id(number), place);
                assert_eq!(wire::tap(&hex), Some(tap), "{line}");
                assert_eq!(reply::tap_event(tap), hex, "{line}");
            }
            other => panic!("a reply or an event: {other}"),
        }
    }
    assert_eq!(count, 29, "every reply and event line is read");
}

#[test]
fn every_invalid_reply_and_event_is_refused() {
    let bad = Some(NotificationError::Plugin(PluginError::BadMessage));
    let mut count = 0;
    for v in invalid().iter().filter(|v| is_from_half(v)) {
        count += 1;
        let hex = bytes(v);
        let refused = match v.name {
            "show-reply" => wire::show_reply(&hex).err(),
            "schedule-reply" => wire::schedule_reply(&hex).err(),
            "remove-reply" | "clear-reply" => wire::empty_reply(&hex).err(),
            "access-reply" | "request-access-reply" => wire::access_reply(&hex).err(),
            "open-settings-reply" => wire::opened_reply(&hex).err(),
            "abilities-reply" => wire::abilities_reply(&hex).err(),
            "tapped" => {
                assert_eq!(wire::tap(&hex), None, "{}", v.line);
                continue;
            }
            other => panic!("a reply or an event: {other}"),
        };
        assert_eq!(refused, bad, "{}", v.line);
    }
    assert_eq!(count, 47, "every invalid reply and event is read");
}
