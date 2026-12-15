//! Checks `plugins/live-update/wire-vectors.txt` against the limits and rules of this crate. The
//! requests are written by `wire`; the test-only decoder below stands for the Kotlin half, which
//! reads them, and the replies are read by `wire`.

use framebind_core::Rgba;
use framebind_core::plugin::{DecodeError, PluginError, Reader};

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

struct Vector {
    method: &'static str,
    line: &'static str,
    fields: &'static str,
    hex: &'static str,
    reason: &'static str,
}

/// The valid and invalid lines of the requests, in file order.
fn vectors() -> (Vec<Vector>, Vec<Vector>) {
    let (valid, invalid) = every_vector();
    let is_request = |v: &Vector| !v.method.ends_with("-reply");
    (
        valid.into_iter().filter(is_request).collect(),
        invalid.into_iter().filter(is_request).collect(),
    )
}

/// The valid and invalid lines of the replies, in file order.
fn reply_vectors() -> (Vec<Vector>, Vec<Vector>) {
    let (valid, invalid) = every_vector();
    let is_reply = |v: &Vector| v.method.ends_with("-reply");
    (
        valid.into_iter().filter(is_reply).collect(),
        invalid.into_iter().filter(is_reply).collect(),
    )
}

/// The valid lines (`fields` set) and the invalid lines (`reason` set), in file order.
fn every_vector() -> (Vec<Vector>, Vec<Vector>) {
    let (mut valid, mut invalid) = (Vec::new(), Vec::new());
    let mut in_invalid = false;
    for line in VECTORS.lines() {
        if line == "# invalid" {
            in_invalid = true;
            continue;
        }
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(" => ").collect();
        assert_eq!(parts.len(), 3, "{line}");
        let (method, middle, last) = (parts[0], parts[1], parts[2]);
        if in_invalid {
            invalid.push(Vector {
                method,
                line,
                fields: "",
                hex: middle,
                reason: last,
            });
        } else {
            valid.push(Vector {
                method,
                line,
                fields: middle,
                hex: last,
                reason: "",
            });
        }
    }
    (valid, invalid)
}

fn from_hex(hex: &str) -> Vec<u8> {
    if hex == "-" {
        return Vec::new();
    }
    assert!(
        hex.len().is_multiple_of(2) && hex == hex.to_lowercase(),
        "{hex}"
    );
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex digit"))
        .collect()
}

fn to_hex(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "-".to_owned();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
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
    for pair in fields.split(" | ") {
        let (key, value) = pair.split_once('=').expect("key=value");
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

// ---- the reference decoder ----

fn decode_progress(r: &mut Reader) -> Result<Progress, DecodeError> {
    Ok(match r.u8()? {
        0 => Progress::None,
        1 => Progress::Indeterminate,
        2 => Progress::Determinate {
            value: r.u32()?,
            max: r.u32()?,
        },
        3 => {
            let value = r.u32()?;
            let mut segments = Vec::new();
            for _ in 0..r.list_len(8)? {
                segments.push(Segment {
                    length: r.u32()?,
                    color: uncolor(r.u32()?),
                });
            }
            let mut points = Vec::new();
            for _ in 0..r.list_len(8)? {
                points.push(Point {
                    position: r.u32()?,
                    color: uncolor(r.u32()?),
                });
            }
            Progress::Journey {
                value,
                segments,
                points,
            }
        }
        _ => return Err(DecodeError::BadTag),
    })
}

fn uncolor(v: u32) -> Rgba {
    let [r, g, b, a] = v.to_be_bytes();
    Rgba(r, g, b, a)
}

fn decode_option_text(r: &mut Reader) -> Result<Option<String>, DecodeError> {
    Ok(if r.option()? {
        Some(r.str()?.to_owned())
    } else {
        None
    })
}

fn decode_content(r: &mut Reader) -> Result<LiveContent, DecodeError> {
    let title = r.str()?.to_owned();
    let text = decode_option_text(r)?;
    let chip_text = decode_option_text(r)?;
    let progress = decode_progress(r)?;
    let countdown_ms = if r.option()? { Some(r.u32()?) } else { None };
    let lock_screen = match r.u8()? {
        0 => LockScreen::Hidden,
        1 => LockScreen::ShownUnlessUserHidesContent {
            public_title: decode_option_text(r)?.map(|t| leak(&t)),
        },
        2 => LockScreen::Shown,
        _ => return Err(DecodeError::BadTag),
    };
    let stale_after_ms = r.u32()?;
    Ok(LiveContent {
        title,
        text,
        chip_text,
        progress,
        countdown_ms,
        lock_screen,
        stale_after_ms,
    })
}

pub(super) fn decode(method: &str, payload: &[u8]) -> Result<Request, DecodeError> {
    let mut r = Reader::new(payload);
    let request = match method {
        "access" | "request-notifications" | "open-promotion-settings" | "end-all" => {
            Request::Empty
        }
        "set-channel-name" => Request::ChannelName(r.str()?.to_owned()),
        "end" => Request::End(r.u32()?),
        "show" => Request::Show(r.u32()?, decode_content(&mut r)?),
        _ => panic!("unknown method {method}"),
    };
    r.finish()?;
    Ok(request)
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
        let request = parse_request(v.method, v.fields);
        assert_eq!(to_hex(&encode(&request)), v.hex, "{}", v.line);
    }
}

#[test]
fn every_valid_vector_decodes_and_passes_the_rules() {
    let (valid, _) = vectors();
    for v in valid {
        let decoded =
            decode(v.method, &from_hex(v.hex)).unwrap_or_else(|e| panic!("{e}: {}", v.line));
        assert_eq!(decoded, parse_request(v.method, v.fields), "{}", v.line);
        assert_eq!(check(&decoded), Ok(()), "{}", v.line);
    }
}

#[test]
fn every_invalid_vector_is_refused_for_its_reason() {
    let (_, invalid) = vectors();
    for v in invalid {
        assert_eq!(
            refusal(v.method, &from_hex(v.hex)).as_deref(),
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
        assert!(valid.iter().any(|v| v.method == method), "valid {method}");
        assert!(
            invalid.iter().any(|v| v.method == method),
            "invalid {method}"
        );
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
        if let Ok(Request::Show(_, content)) = decode(v.method, &from_hex(v.hex)) {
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
        if let Ok(Request::Show(_, content)) = decode(v.method, &from_hex(v.hex)) {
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
            decode(v.method, &from_hex(v.hex)),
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
            decode(v.method, &from_hex(v.hex)),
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

fn pairs(fields: &str) -> Vec<(&str, &str)> {
    fields
        .split(" | ")
        .map(|pair| pair.split_once('=').expect("key=value"))
        .collect()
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
            read_reply(v.method, &from_hex(v.hex)),
            Ok(parse_reply(v.method, v.fields)),
            "{}",
            v.line
        );
    }
}

#[test]
fn every_invalid_reply_vector_is_bad_message() {
    let (_, invalid) = reply_vectors();
    assert!(!invalid.is_empty());
    for v in invalid {
        let no_payload = ["set-channel-name-reply", "end-reply", "end-all-reply"];
        assert!(
            !no_payload.contains(&v.method),
            "the plugin reads no such reply: {}",
            v.line
        );
        assert_eq!(v.reason, "BadMessage", "{}", v.line);
        assert_eq!(
            read_reply(v.method, &from_hex(v.hex)),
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
        assert!(valid.iter().any(|v| v.method == method), "valid {method}");
    }
    for method in [
        "access-reply",
        "request-notifications-reply",
        "open-promotion-settings-reply",
        "show-reply",
    ] {
        assert!(
            invalid.iter().any(|v| v.method == method),
            "invalid {method}"
        );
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
        .filter(|v| v.method == "show-reply")
        .filter_map(|v| match parse_reply(v.method, v.fields) {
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
            .filter_map(|v| match decode(v.method, &from_hex(v.hex)) {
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
