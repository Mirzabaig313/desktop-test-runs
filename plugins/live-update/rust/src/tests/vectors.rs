//! Checks `plugins/live-update/wire-vectors.txt` against the limits and rules of this crate. The
//! requests are written by `wire` and read by `platform`, and the replies are written by `platform`
//! and read by `wire`.

use std::sync::Arc;

use framebind_core::Rgba;
use framebind_core::plugin::{DecodeError, PluginError};
use framebind_test::plugin::half::HalfDriver;
use framebind_test::wire_vectors::{self, Vector, hex_field, hex_text, sections};

use crate::platform::tests::FakeScreen;
use crate::platform::{self, LiveUpdateEngine, PostedContent, PostedLockScreen, decode, reply};
use crate::status::{Access, Promotion, PromotionAccess};
use crate::validate::validate_channel_name;
use crate::wire::{self, Outcome, ShowReply};
use crate::{
    ContentError, DEFAULT_STALE_AFTER_MS, LiveContent, LockScreen, MAX_MESSAGE_BYTES, Point,
    Progress, Segment,
};

use super::{WHITE, titled_as};

const VECTORS: &str = include_str!("../../../wire-vectors.txt");

/// What a method's request carries, as the vectors describe it.
#[derive(Debug, PartialEq)]
pub(super) enum Request {
    Empty,
    ChannelName(String),
    End(u32),
    Show(u32, LiveContent),
}

/// The valid and invalid lines of the requests, in file order.
fn vectors() -> (Vec<Vector<'static>>, Vec<Vector<'static>>) {
    let (valid, invalid) = every_vector();
    let is_request = |v: &Vector| !v.name.ends_with("-reply");
    (
        valid.into_iter().filter(is_request).collect(),
        invalid.into_iter().filter(is_request).collect(),
    )
}

/// The valid and invalid lines of the replies, in file order.
fn reply_vectors() -> (Vec<Vector<'static>>, Vec<Vector<'static>>) {
    let (valid, invalid) = every_vector();
    let is_reply = |v: &Vector| v.name.ends_with("-reply");
    (
        valid.into_iter().filter(is_reply).collect(),
        invalid.into_iter().filter(is_reply).collect(),
    )
}

/// The valid lines and the invalid lines of the file, in file order.
fn every_vector() -> (Vec<Vector<'static>>, Vec<Vector<'static>>) {
    sections(VECTORS).expect("every vector line has three parts")
}

/// The bytes a hex field gives; `-` is none.
fn from_hex(hex: &str) -> Vec<u8> {
    hex_field(hex).unwrap_or_else(|e| panic!("{e}: {hex}"))
}

// ---- the description in the valid section ----

fn rgba(hex: &str) -> Rgba {
    let v = u32::from_str_radix(hex, 16).expect("8 hex digits");
    assert_eq!(hex.len(), 8, "{hex}");
    let [r, g, b, a] = v.to_be_bytes();
    Rgba(r, g, b, a)
}

fn items(text: &str) -> Vec<(u32, Rgba)> {
    if text == "-" {
        return Vec::new();
    }
    text.split('+')
        .map(|item| {
            let (number, color) = item.split_once('/').expect("number/color");
            (number.parse().expect("number"), rgba(color))
        })
        .collect()
}

fn parse_progress(text: &str) -> Progress {
    if text == "none" {
        return Progress::None;
    }
    if text == "indeterminate" {
        return Progress::Indeterminate;
    }
    if let Some(rest) = text.strip_prefix("determinate:") {
        let (value, max) = rest.split_once('/').expect("value/max");
        return Progress::Determinate {
            value: value.parse().expect("value"),
            max: max.parse().expect("max"),
        };
    }
    let rest = text.strip_prefix("journey:").expect("a progress");
    let mut parts = rest.split(':');
    let value = parts.next().expect("value").parse().expect("value");
    let segments = items(parts.next().expect("segments"))
        .into_iter()
        .map(|(length, color)| Segment { length, color })
        .collect();
    let points = items(parts.next().expect("points"))
        .into_iter()
        .map(|(position, color)| Point { position, color })
        .collect();
    Progress::Journey {
        value,
        segments,
        points,
    }
}

fn parse_lock(text: &str) -> LockScreen {
    match text {
        "hidden" => LockScreen::Hidden,
        "shown" => LockScreen::Shown,
        "unless-hidden" => LockScreen::ShownUnlessUserHidesContent { public_title: None },
        _ => LockScreen::ShownUnlessUserHidesContent {
            public_title: Some(leak(text.strip_prefix("unless-hidden:").expect("a lock"))),
        },
    }
}

/// A public title is a `&'static str`; the vectors' texts are leaked on purpose, in tests only.
fn leak(text: &str) -> &'static str {
    text.to_owned().leak()
}

fn parse_show(fields: &str) -> Request {
    let mut id = None;
    let mut content = LiveContent::default();
    let mut has_title = false;
    for (key, value) in pairs(fields) {
        match key {
            "id" => id = Some(value.parse().expect("id")),
            "title" => {
                content.title = value.to_owned();
                has_title = true;
            }
            "text" => content.text = Some(value.to_owned()),
            "chip" => content.chip_text = Some(value.to_owned()),
            "progress" => content.progress = parse_progress(value),
            "countdown" => content.countdown_ms = Some(value.parse().expect("countdown")),
            "lock" => content.lock_screen = parse_lock(value),
            "stale" => content.stale_after_ms = value.parse().expect("stale"),
            _ => panic!("unknown key {key}"),
        }
    }
    assert!(has_title, "{fields}");
    Request::Show(id.expect("a show has an id"), content)
}

fn parse_request(method: &str, fields: &str) -> Request {
    match method {
        "access" | "request-notifications" | "open-promotion-settings" | "end-all" => {
            assert_eq!(fields, "-");
            Request::Empty
        }
        "set-channel-name" => {
            Request::ChannelName(fields.strip_prefix("name=").expect("name=").to_owned())
        }
        "end" => Request::End(
            fields
                .strip_prefix("id=")
                .expect("id=")
                .parse()
                .expect("id"),
        ),
        "show" => parse_show(fields),
        _ => panic!("unknown method {method}"),
    }
}

// ---- the requests, written by the crate ----

fn encode(request: &Request) -> Vec<u8> {
    match request {
        Request::Empty => Vec::new(),
        Request::ChannelName(name) => wire::channel_name(name).finish(),
        Request::End(id) => wire::end(*id),
        Request::Show(id, content) => wire::show(*id, content).finish(),
    }
}

// ---- the requests, read by the platform module ----

/// The content with texts of its own. A public title is a `&'static str`, so it is leaked, in
/// tests only.
pub(crate) fn owned(content: &PostedContent<'_>) -> LiveContent {
    LiveContent {
        title: content.title.to_owned(),
        text: content.text.map(str::to_owned),
        chip_text: content.chip_text.map(str::to_owned),
        progress: content.progress.clone().into_owned(),
        countdown_ms: content.countdown_ms,
        lock_screen: match content.lock_screen {
            PostedLockScreen::Hidden => LockScreen::Hidden,
            PostedLockScreen::ShownUnlessUserHidesContent { public_title } => {
                LockScreen::ShownUnlessUserHidesContent {
                    public_title: public_title.map(leak),
                }
            }
            PostedLockScreen::Shown => LockScreen::Shown,
        },
        stale_after_ms: content.stale_after_ms,
    }
}

pub(super) fn decode(method: &str, payload: &[u8]) -> Result<Request, DecodeError> {
    Ok(match method {
        "access" | "request-notifications" | "open-promotion-settings" | "end-all" => {
            decode::decode_empty(payload)?;
            Request::Empty
        }
        "set-channel-name" => {
            Request::ChannelName(decode::decode_channel_name(payload)?.to_owned())
        }
        "end" => Request::End(decode::decode_end(payload)?),
        "show" => {
            let (id, content) = decode::decode_show(payload)?;
            Request::Show(id, owned(&content))
        }
        _ => panic!("unknown method {method}"),
    })
}

/// The rules the plugin applies to a request it decoded.
fn check(request: &Request) -> Result<(), ContentError> {
    match request {
        Request::ChannelName(name) => validate_channel_name(name),
        Request::Show(_, content) => content.validate(),
        Request::Empty | Request::End(_) => Ok(()),
    }
}

/// `BadMessage` for bytes that do not decode, else the content error's `Debug` text.
fn refusal(method: &str, payload: &[u8]) -> Option<String> {
    match decode(method, payload) {
        Err(_) => Some("BadMessage".to_owned()),
        Ok(request) => check(&request).err().map(|e| format!("{e:?}")),
    }
}

// ---- the tests ----

#[test]
fn every_valid_vector_encodes_to_its_hex() {
    let (valid, _) = vectors();
    for v in valid {
        let request = parse_request(v.name, v.fields);
        assert_eq!(hex_text(&encode(&request)), v.hex, "{}", v.line);
    }
}

#[test]
fn every_valid_vector_decodes_and_passes_the_rules() {
    let (valid, _) = vectors();
    for v in valid {
        let decoded =
            decode(v.name, &from_hex(v.hex)).unwrap_or_else(|e| panic!("{e}: {}", v.line));
        assert_eq!(decoded, parse_request(v.name, v.fields), "{}", v.line);
        assert_eq!(check(&decoded), Ok(()), "{}", v.line);
    }
}

#[test]
fn every_invalid_vector_is_refused_for_its_reason() {
    let (_, invalid) = vectors();
    for v in invalid {
        assert_eq!(
            refusal(v.name, &from_hex(v.hex)).as_deref(),
            Some(v.reason),
            "{}",
            v.line
        );
    }
}

#[test]
fn the_vectors_cover_every_method_and_every_refusal() {
    let (valid, invalid) = vectors();
    for method in [
        "access",
        "request-notifications",
        "open-promotion-settings",
        "set-channel-name",
        "show",
        "end",
        "end-all",
    ] {
        assert!(valid.iter().any(|v| v.name == method), "valid {method}");
        assert!(invalid.iter().any(|v| v.name == method), "invalid {method}");
    }
    let reasons: Vec<&str> = invalid.iter().map(|v| v.reason).collect();
    for reason in [
        "BadMessage",
        "EmptyTitle",
        "TooLong(Title)",
        "TooLong(Text)",
        "TooLong(ChipText)",
        "TooLong(PublicTitle)",
        "TooLong(ChannelName)",
        "BadCharacter(Title)",
        "BadCharacter(Text)",
        "BadCharacter(ChipText)",
        "BadCharacter(PublicTitle)",
        "BadCharacter(ChannelName)",
        "OutOfRange(ChannelName)",
        "OutOfRange(Progress)",
        "OutOfRange(Segments)",
        "OutOfRange(Points)",
        "OutOfRange(Countdown)",
        "OutOfRange(StaleAfter)",
        "TooManyItems(Segments)",
        "TooManyItems(Points)",
    ] {
        assert!(reasons.contains(&reason), "no vector for {reason}");
    }
}

#[test]
fn every_valid_message_fits_the_channel_limit() {
    let (valid, _) = vectors();
    for v in valid {
        assert!(from_hex(v.hex).len() <= MAX_MESSAGE_BYTES, "{}", v.line);
    }
}

#[test]
fn the_largest_valid_show_is_under_700_bytes() {
    let content = LiveContent {
        title: "😀".repeat(24),
        text: Some("😀".repeat(48)),
        chip_text: Some("😀".repeat(7)),
        progress: Progress::Journey {
            value: 0,
            segments: vec![
                Segment {
                    length: 1,
                    color: WHITE
                };
                10
            ],
            points: [1, 2, 3, 4]
                .map(|position| Point {
                    position,
                    color: WHITE,
                })
                .to_vec(),
        },
        countdown_ms: Some(1),
        lock_screen: LockScreen::ShownUnlessUserHidesContent {
            public_title: Some("😀".repeat(24).leak()),
        },
        stale_after_ms: DEFAULT_STALE_AFTER_MS,
    };
    assert_eq!(content.validate(), Ok(()));
    let size = encode(&Request::Show(u32::MAX, content)).len();
    assert!(size < 700, "{size} bytes");
    assert!(size <= MAX_MESSAGE_BYTES);
}

#[test]
fn the_vectors_hold_every_forbidden_character_class() {
    let (_, invalid) = vectors();
    let mut seen = std::collections::BTreeSet::new();
    for v in invalid.iter().filter(|v| v.reason == "BadCharacter(Title)") {
        if let Ok(Request::Show(_, content)) = decode(v.name, &from_hex(v.hex)) {
            seen.extend(content.title.chars().filter(|c| !c.is_ascii_alphanumeric()));
        }
    }
    for c in [
        '\u{7}', '\n', '\u{7f}', '\u{85}', '\u{2028}', '\u{2029}', '\u{200E}', '\u{200F}',
        '\u{061C}', '\u{202A}', '\u{202E}', '\u{2066}', '\u{2069}', '\u{200B}', '\u{2060}',
        '\u{FEFF}', '\u{00AD}', '\u{3164}', '\u{115F}', '\u{1160}', '\u{FFA0}',
    ] {
        assert!(seen.contains(&c), "U+{:04X}", u32::from(c));
    }
}

#[test]
fn the_vectors_accept_neighbours_of_refused_ranges() {
    let (valid, _) = vectors();
    let mut seen = std::collections::BTreeSet::new();
    for v in &valid {
        if let Ok(Request::Show(_, content)) = decode(v.name, &from_hex(v.hex)) {
            seen.extend(content.title.chars());
        }
    }
    for c in [
        '\u{2027}', '\u{202F}', '\u{2065}', '\u{206A}', '\u{061B}', '\u{061D}', '\u{200D}',
        '\u{200C}', '\u{00A0}',
    ] {
        assert!(seen.contains(&c), "U+{:04X}", u32::from(c));
    }
}

#[test]
fn the_vectors_hold_equals_and_colon_texts() {
    let (valid, _) = vectors();
    let found = valid.iter().any(|v| {
        matches!(
            decode(v.name, &from_hex(v.hex)),
            Ok(Request::Show(_, LiveContent {
                title,
                lock_screen: LockScreen::ShownUnlessUserHidesContent { public_title: Some(p) },
                ..
            })) if title.contains('=') && p.contains(':')
        )
    });
    assert!(found);
}

#[test]
fn the_vectors_hold_an_empty_public_title() {
    let (valid, _) = vectors();
    let found = valid.iter().any(|v| {
        matches!(
            decode(v.name, &from_hex(v.hex)),
            Ok(Request::Show(
                _,
                LiveContent {
                    lock_screen: LockScreen::ShownUnlessUserHidesContent {
                        public_title: Some("")
                    },
                    ..
                }
            ))
        )
    });
    assert!(found);
}

// ---- the replies, read by the crate ----

/// What a reply carries, as the vectors describe it.
#[derive(Debug, PartialEq)]
enum Reply {
    Empty,
    Access(Access),
    Opened(bool),
    Show(ShowReply),
}

fn flag(text: &str) -> bool {
    match text {
        "true" => true,
        "false" => false,
        _ => panic!("true or false: {text}"),
    }
}

fn parse_access_promotion(text: &str) -> PromotionAccess {
    match text {
        "allowed" => PromotionAccess::Allowed,
        "not-allowed" => PromotionAccess::NotAllowed,
        "unsupported" => PromotionAccess::Unsupported,
        _ => panic!("an access promotion: {text}"),
    }
}

fn parse_show_promotion(text: &str) -> Promotion {
    match text {
        "promoted" => Promotion::Promoted,
        "requested" => Promotion::Requested,
        "not-allowed" => Promotion::NotAllowed,
        "unsupported" => Promotion::Unsupported,
        _ => panic!("a show promotion: {text}"),
    }
}

fn parse_outcome(text: &str) -> Outcome {
    match text {
        "shown" => Outcome::Shown,
        "notifications-off" => Outcome::NotificationsOff,
        "channel-off" => Outcome::ChannelOff,
        "removed" => Outcome::Removed,
        _ => panic!("an outcome: {text}"),
    }
}

/// The `key=value` pairs of a valid line's fields.
fn pairs(fields: &str) -> Vec<(&str, &str)> {
    wire_vectors::pairs(fields).unwrap_or_else(|e| panic!("{e}: {fields}"))
}

fn parse_reply(method: &str, fields: &str) -> Reply {
    match method {
        "access-reply" | "request-notifications-reply" => {
            let [
                ("notifications", n),
                ("promotion", p),
                ("platform_level", s),
            ] = pairs(fields)[..]
            else {
                panic!("notifications, promotion, platform_level: {fields}");
            };
            Reply::Access(Access {
                notifications: flag(n),
                promotion: parse_access_promotion(p),
                platform_level: s.parse().expect("platform_level"),
            })
        }
        "open-promotion-settings-reply" => {
            Reply::Opened(flag(fields.strip_prefix("opened=").expect("opened=")))
        }
        "show-reply" => {
            let [("outcome", o), ("promotion", p)] = pairs(fields)[..] else {
                panic!("outcome, promotion: {fields}");
            };
            Reply::Show(ShowReply {
                outcome: parse_outcome(o),
                promotion: parse_show_promotion(p),
            })
        }
        "set-channel-name-reply" | "end-reply" | "end-all-reply" => {
            assert_eq!(fields, "-");
            Reply::Empty
        }
        _ => panic!("unknown reply {method}"),
    }
}

fn read_reply(method: &str, bytes: &[u8]) -> Result<Reply, PluginError> {
    match method {
        "access-reply" | "request-notifications-reply" => {
            wire::access_reply(bytes).map(Reply::Access)
        }
        "open-promotion-settings-reply" => wire::opened_reply(bytes).map(Reply::Opened),
        "show-reply" => wire::show_reply(bytes).map(Reply::Show),
        "set-channel-name-reply" | "end-reply" | "end-all-reply" => {
            assert!(bytes.is_empty(), "the replies with no payload have none");
            Ok(Reply::Empty)
        }
        _ => panic!("unknown reply {method}"),
    }
}

#[test]
fn every_valid_reply_vector_is_read() {
    let (valid, _) = reply_vectors();
    assert!(!valid.is_empty());
    for v in valid {
        assert_eq!(
            read_reply(v.name, &from_hex(v.hex)),
            Ok(parse_reply(v.name, v.fields)),
            "{}",
            v.line
        );
    }
}

#[test]
fn every_valid_reply_vector_is_written() {
    let (valid, _) = reply_vectors();
    for v in valid {
        let bytes = match parse_reply(v.name, v.fields) {
            Reply::Empty => reply::empty_reply(),
            Reply::Access(access) => reply::access_reply(access),
            Reply::Opened(opened) => reply::opened_reply(opened),
            Reply::Show(reply) => reply::show_reply(reply),
        };
        assert_eq!(hex_text(&bytes), v.hex, "{}", v.line);
    }
}

fn method_number(method: &str) -> u32 {
    match method {
        "access" => platform::ACCESS,
        "request-notifications" => platform::REQUEST_NOTIFICATIONS,
        "open-promotion-settings" => platform::OPEN_PROMOTION_SETTINGS,
        "set-channel-name" => platform::SET_CHANNEL_NAME,
        "show" => platform::SHOW,
        "end" => platform::END,
        "end-all" => platform::END_ALL,
        _ => panic!("unknown method {method}"),
    }
}

#[test]
fn the_engine_answers_every_valid_request() {
    let (valid, _) = vectors();
    for v in valid {
        let screen = FakeScreen::hiding();
        let engine = Arc::new(LiveUpdateEngine::with_fake_clock(Arc::clone(&screen)));
        engine.refuse_pace_thread();
        let driver = HalfDriver::new(engine);
        let ticket = driver.call(method_number(v.name), from_hex(v.hex));
        driver.wait_for_calls();
        screen.answer_the_question();
        let answer = ticket
            .answer()
            .unwrap_or_else(|e| panic!("{e}: {}", v.line));
        read_reply(&format!("{}-reply", v.name), &answer)
            .unwrap_or_else(|e| panic!("{e}: {}", v.line));
        if let Request::Show(_, mut content) = parse_request(v.name, v.fields) {
            // The surface gets the time that a countdown needs: its end and a minute more.
            let countdown_end = content.countdown_ms.map_or(0, |ms| ms + 60_000);
            content.stale_after_ms = content.stale_after_ms.max(countdown_end);
            assert_eq!(screen.posts(), [(0, content)], "{}", v.line);
        }
    }
}

#[test]
fn the_engine_refuses_every_invalid_request() {
    let (_, invalid) = vectors();
    let screen = FakeScreen::new();
    let engine = Arc::new(LiveUpdateEngine::with_fake_clock(Arc::clone(&screen)));
    let driver = HalfDriver::new(engine);
    for v in invalid {
        let answer = driver.call(method_number(v.name), from_hex(v.hex)).answer();
        assert_eq!(answer, Err(PluginError::BadMessage), "{}", v.line);
    }
    assert!(screen.is_untouched());
}

#[test]
fn every_invalid_reply_vector_is_bad_message() {
    let (_, invalid) = reply_vectors();
    assert!(!invalid.is_empty());
    for v in invalid {
        let no_payload = ["set-channel-name-reply", "end-reply", "end-all-reply"];
        assert!(
            !no_payload.contains(&v.name),
            "the plugin reads no such reply: {}",
            v.line
        );
        assert_eq!(v.reason, "BadMessage", "{}", v.line);
        assert_eq!(
            read_reply(v.name, &from_hex(v.hex)),
            Err(PluginError::BadMessage),
            "{}",
            v.line
        );
    }
}

#[test]
fn the_vectors_hold_the_reply_of_every_method() {
    let (valid, invalid) = reply_vectors();
    for method in [
        "access-reply",
        "request-notifications-reply",
        "open-promotion-settings-reply",
        "set-channel-name-reply",
        "show-reply",
        "end-reply",
        "end-all-reply",
    ] {
        assert!(valid.iter().any(|v| v.name == method), "valid {method}");
    }
    for method in [
        "access-reply",
        "request-notifications-reply",
        "open-promotion-settings-reply",
        "show-reply",
    ] {
        assert!(invalid.iter().any(|v| v.name == method), "invalid {method}");
    }
}

#[test]
fn the_writers_are_sensitive_and_show_no_text() {
    let writers = [
        format!("{:?}", wire::show(1, &titled_as("SecretTitleText"))),
        format!("{:?}", wire::channel_name("SecretChannelName")),
    ];
    for debug in writers {
        assert!(debug.contains("sensitive: true"), "{debug}");
        assert!(!debug.contains("Secret"), "{debug}");
    }
}

#[test]
fn the_vectors_hold_every_show_outcome_and_promotion() {
    let (valid, _) = reply_vectors();
    let shows: Vec<ShowReply> = valid
        .iter()
        .filter(|v| v.name == "show-reply")
        .filter_map(|v| match parse_reply(v.name, v.fields) {
            Reply::Show(reply) => Some(reply),
            _ => None,
        })
        .collect();
    for outcome in [
        Outcome::Shown,
        Outcome::NotificationsOff,
        Outcome::ChannelOff,
        Outcome::Removed,
    ] {
        assert!(shows.iter().any(|r| r.outcome == outcome), "{outcome:?}");
    }
    for promotion in [
        Promotion::Promoted,
        Promotion::Requested,
        Promotion::NotAllowed,
        Promotion::Unsupported,
    ] {
        assert!(
            shows.iter().any(|r| r.promotion == promotion),
            "{promotion:?}"
        );
    }
}

#[test]
fn every_reply_fits_the_channel_limit() {
    let (valid, invalid) = reply_vectors();
    for v in valid.iter().chain(&invalid) {
        assert!(from_hex(v.hex).len() <= MAX_MESSAGE_BYTES, "{}", v.line);
    }
}

#[test]
fn the_method_numbers_are_those_of_the_header() {
    for (name, number) in [
        ("access", wire::ACCESS),
        ("request-notifications", wire::REQUEST_NOTIFICATIONS),
        ("open-promotion-settings", wire::OPEN_PROMOTION_SETTINGS),
        ("set-channel-name", wire::SET_CHANNEL_NAME),
        ("show", wire::SHOW),
        ("end", wire::END),
        ("end-all", wire::END_ALL),
    ] {
        let line = VECTORS
            .lines()
            .find(|l| l.starts_with(&format!("#   {name} ")))
            .unwrap_or_else(|| panic!("no header line for {name}"));
        assert!(line.contains(&format!("({number})")), "{line}");
    }
}

#[test]
fn the_vectors_hold_each_blank_title_class() {
    let (valid, invalid) = vectors();
    let titles = |lines: &[Vector], reason: Option<&str>| -> String {
        lines
            .iter()
            .filter(|v| reason.is_none_or(|r| v.reason == r))
            .filter_map(|v| match decode(v.name, &from_hex(v.hex)) {
                Ok(Request::Show(_, content)) => Some(content.title),
                _ => None,
            })
            .collect()
    };
    let refused = titles(&invalid, Some("EmptyTitle"));
    for (class, range) in [
        ("tag characters", '\u{E0000}'..='\u{E007F}'),
        ("variation selectors", '\u{FE00}'..='\u{FE0F}'),
        (
            "supplementary variation selectors",
            '\u{E0100}'..='\u{E01EF}',
        ),
        ("invisible operators", '\u{2061}'..='\u{2064}'),
        ("the Mongolian vowel separator", '\u{180E}'..='\u{180E}'),
        ("the combining grapheme joiner", '\u{034F}'..='\u{034F}'),
        ("the Braille blank", '\u{2800}'..='\u{2800}'),
    ] {
        assert!(refused.chars().any(|c| range.contains(&c)), "{class}");
    }
    let accepted = titles(&valid, None);
    assert!(
        accepted.contains('\u{FE0F}'),
        "an emoji with a variation selector"
    );
    assert!(accepted.contains('\u{E007F}'), "a flag with tag characters");
}
