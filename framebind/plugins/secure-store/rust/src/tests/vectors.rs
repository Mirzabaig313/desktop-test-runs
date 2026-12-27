//! `plugins/secure-store/wire-vectors.txt` against this crate: the requests that the app's side
//! writes, the replies in both directions, and the error codes. `platform::tests::request_reader`
//! reads the requests.

use framebind_test::wire_vectors::{self, Vector, hex_field, sections, text_field};

use crate::platform::reply as half_reply;
use crate::platform::{CLEAR, DELETE, ErrorCode, GET, PUT, SECURITY, UNLOCK};
use crate::wire::{Malformed, Switches, reply, request};
use crate::{KeyHolder, Readers, Secret, SecureStoreError, StoreSecurity};

const VECTORS: &str = include_str!("../../../wire-vectors.txt");

/// The valid lines and the invalid lines of the file, in file order.
pub(crate) fn vectors() -> (Vec<Vector<'static>>, Vec<Vector<'static>>) {
    sections(VECTORS).expect("every vector line has three parts")
}

/// The bytes a hex field gives; `-` is none, and `{n}` repeats the byte before it.
pub(crate) fn bytes(hex: &str) -> Vec<u8> {
    hex_field(hex).unwrap_or_else(|e| panic!("{e}: {hex}"))
}

pub(crate) fn is_reply(line: &Vector) -> bool {
    line.name.ends_with("-reply")
}

/// The number of the method that a request line or a reply line names.
pub(crate) fn method_of(name: &str) -> u32 {
    match name.trim_end_matches("-reply") {
        "put" => PUT,
        "get" => GET,
        "delete" => DELETE,
        "clear" => CLEAR,
        "security" => SECURITY,
        "unlock" => UNLOCK,
        other => panic!("a method: {other}"),
    }
}

/// What a request line's fields name.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct RequestFields {
    pub(crate) switches: Option<Switches>,
    pub(crate) name: Option<String>,
    pub(crate) secret: Option<Vec<u8>>,
}

fn pairs(fields: &str) -> Vec<(&str, &str)> {
    match fields {
        "-" => Vec::new(),
        fields => wire_vectors::pairs(fields).unwrap_or_else(|e| panic!("{e}: {fields}")),
    }
}

pub(crate) fn request_fields(fields: &str) -> RequestFields {
    let mut read = RequestFields::default();
    for (key, value) in pairs(fields) {
        match key {
            "switches" => read.switches = Some(Switches(bytes(value)[0])),
            "name" => read.name = Some(text_field(value).expect("a text")),
            "secret" => read.secret = Some(bytes(value)),
            other => panic!("a request's field: {other}"),
        }
    }
    read
}

#[test]
fn the_request_lines_are_what_the_app_writes() {
    let (valid, _) = vectors();
    let requests: Vec<&Vector> = valid.iter().filter(|line| !is_reply(line)).collect();
    assert_eq!(requests.len(), 24, "every request line is read");
    for line in requests {
        let fields = request_fields(line.fields);
        let switches = || fields.switches.expect("the switches");
        let name = || fields.name.as_deref().expect("a name");
        let secret = || fields.secret.as_deref().expect("a secret");
        let written = match method_of(line.name) {
            PUT => request::put(switches(), name(), secret()),
            GET => request::get(switches(), name()),
            DELETE => request::delete(name()),
            CLEAR => request::clear(),
            SECURITY => request::security(switches()),
            _ => request::unlock(switches()),
        };
        assert_eq!(written.finish(), bytes(line.hex), "{}", line.line);
    }
}

const READERS: [(&str, Readers); 2] = [
    ("this-app", Readers::ThisApp),
    ("any-program-of-the-user", Readers::AnyProgramOfTheUser),
];

const KEYS: [(&str, KeyHolder); 8] = [
    ("strong-box", KeyHolder::StrongBox),
    ("trusted-environment", KeyHolder::TrustedEnvironment),
    ("secure-enclave", KeyHolder::SecureEnclave),
    ("tpm", KeyHolder::Tpm),
    ("software", KeyHolder::Software),
    ("sign-in-password", KeyHolder::SignInPassword),
    ("unknown", KeyHolder::Unknown),
    ("not-made", KeyHolder::NotMade),
];

fn named<T: Copy>(table: &[(&str, T)], name: &str) -> T {
    let row = table.iter().find(|(known, _)| *known == name);
    row.unwrap_or_else(|| panic!("a name of the table: {name}"))
        .1
}

/// What a reply says.
#[derive(Debug, PartialEq, Eq)]
enum Said {
    Nothing,
    Found(Option<Vec<u8>>),
    Deleted(bool),
    Security(StoreSecurity),
}

/// What a reply line's fields name.
fn said_by(fields: &str) -> Said {
    match pairs(fields)[..] {
        [] => Said::Nothing,
        [("found", "none")] => Said::Found(None),
        [("found", hex)] => Said::Found(Some(bytes(hex))),
        [("deleted", was_there)] => Said::Deleted(was_there.parse().expect("a bool")),
        [("readers", readers), ("key", key)] => Said::Security(StoreSecurity::new(
            named(&READERS, readers),
            named(&KEYS, key),
        )),
        _ => panic!("a reply's fields: {fields}"),
    }
}

/// What the app's side reads.
fn read(method: u32, message: Vec<u8>) -> Result<Said, Malformed> {
    match method {
        GET => reply::read_found(message.into())
            .map(|secret| Said::Found(secret.map(|secret| secret.expose().to_vec()))),
        DELETE => reply::read_deleted(&message).map(Said::Deleted),
        SECURITY => reply::read_security(&message).map(Said::Security),
        _ => reply::read_empty(&message).map(|()| Said::Nothing),
    }
}

/// What a platform half writes.
fn written(said: Said) -> Vec<u8> {
    let reply = match said {
        Said::Nothing => half_reply::empty(),
        Said::Found(None) => half_reply::none(),
        Said::Found(Some(secret)) => half_reply::found(&Secret::new(secret.into())),
        Said::Deleted(was_there) => half_reply::deleted(was_there),
        Said::Security(security) => half_reply::security(security),
    };
    assert_eq!(reply.as_bytes().first(), Some(&1));
    reply.into_vec()
}

#[test]
fn vectors_decode_and_encode() {
    let (valid, _) = vectors();
    let replies: Vec<&Vector> = valid.iter().filter(|line| is_reply(line)).collect();
    assert_eq!(replies.len(), 18, "every reply line is read");
    for line in replies {
        let message = bytes(line.hex);
        let said = said_by(line.fields);
        let read = read(method_of(line.name), message.clone());
        assert_eq!(read.as_ref(), Ok(&said), "{}", line.line);
        assert_eq!(written(said), message, "{}", line.line);
    }
}

#[test]
fn every_refused_reply_is_malformed() {
    let (_, invalid) = vectors();
    let replies: Vec<&Vector> = invalid.iter().filter(|line| is_reply(line)).collect();
    assert!(replies.len() > 35, "every refused reply line is read");
    for line in replies {
        assert_eq!(line.reason, "BadMessage", "{}", line.line);
        let read = read(method_of(line.name), bytes(line.hex));
        assert_eq!(read, Err(Malformed), "{}", line.line);
    }
}

#[test]
fn the_error_codes_match_the_file() {
    let rows: Vec<(i32, &str, &str)> = VECTORS
        .lines()
        .filter_map(|line| line.strip_prefix("#   code "))
        .map(|row| {
            let (number, rest) = row.split_once(' ').expect("a number and a name");
            let (name, sentence) = rest.split_once(": ").expect("a name and its sentence");
            (number.parse().expect("a code"), name, sentence)
        })
        .collect();
    assert_eq!(rows.len(), 17);
    for (expected, (number, name, sentence)) in (1..).zip(rows) {
        assert_eq!(number, expected);
        let code = ErrorCode::from_number(number).expect("a known code");
        assert_eq!(
            (format!("{code:?}"), code.message()),
            (name.to_owned(), sentence)
        );
        let error = SecureStoreError::from(code);
        assert_eq!(
            (format!("{error:?}"), error.to_string()),
            (name.to_owned(), sentence.to_owned())
        );
    }
}

#[test]
fn the_method_numbers_match_the_file() {
    for name in ["put", "get", "delete", "clear", "security", "unlock"] {
        let start = format!("#   {name} ");
        let line = VECTORS.lines().find(|line| line.starts_with(&start));
        let line = line.expect("the file lists the method");
        let number = format!("({})", method_of(name));
        assert!(line.contains(&number), "{line}");
    }
}
