//! What libcurl is told for a request, as data: every option of every method, the header lines,
//! the error table, and that one refused option sends nothing.

use std::cell::Cell;

use framebind_plugin_https::platform::ErrorCode;

use super::{DELETE, GET, PATCH, POST, PUT, Wire, task_of};
use crate::curl_rules::codes::code_of;
use crate::curl_rules::settings::{Setting, header_lines, option, send, settings, url_text};

const MODERN: u32 = 0x08_0e_01;

/// The settings of `wire` on libcurl `version`, each as one line.
fn shown(wire: &Wire, version: u32) -> Vec<String> {
    let task = task_of(wire);
    let url = url_text(&task).expect("no NUL");
    settings(&task, url.as_c_str(), version, None)
        .iter()
        .map(|setting| match setting {
            Setting::Long(option, value) => format!("{option} = {value}"),
            Setting::Size(option, value) => format!("{option} = size {value}"),
            Setting::Text(option, text) => format!("{option} = {:?}", text.to_string_lossy()),
            Setting::Body(option, bytes) => format!("{option} = body of {}", bytes.len()),
            Setting::Clear(option) => format!("{option} = null"),
            Setting::Certificate(option, _) => format!("{option} = certificate"),
            Setting::Callback(option, callback) => format!("{option} = {callback:?}"),
            Setting::Context(option) => format!("{option} = context"),
            Setting::HeaderList(option) => format!("{option} = header list"),
        })
        .collect()
}

/// The settings every request gets.
const ALWAYS: [&str; 25] = [
    "41 = 0",
    "10318 = \"https\"",
    "10319 = \"https\"",
    "52 = 0",
    "285 = 0",
    "265 = 0",
    "64 = 1",
    "81 = 2",
    "32 = 6",
    "248 = 1",
    "249 = 2",
    "250 = 6",
    "51 = 0",
    "229 = 1",
    "234 = 1",
    "99 = 1",
    "10002 = \"https://api.example.com/a\"",
    "156 = 10000",
    "155 = 30000",
    "20011 = Write",
    "10001 = context",
    "20079 = Header",
    "10029 = context",
    "20219 = Progress",
    "10057 = context",
];

#[test]
fn every_request_gets_the_whole_table() {
    let mut want: Vec<&str> = ALWAYS.to_vec();
    want.extend(["43 = 0", "10023 = header list", "10102 = \"\"", "80 = 1"]);
    assert_eq!(shown(&Wire::new(GET), MODERN), want);
}

#[test]
fn every_method_but_get_carries_a_body_length_on_a_fresh_connection() {
    for (method, name) in [
        (POST, None),
        (PUT, Some("PUT")),
        (PATCH, Some("PATCH")),
        (DELETE, Some("DELETE")),
    ] {
        let mut want = vec![
            "84 = 2".to_owned(),
            "74 = 1".to_owned(),
            "75 = 1".to_owned(),
            "30120 = size 0".to_owned(),
        ];
        want.push("10015 = body of 0".to_owned());
        want.extend(name.map(|name| format!("10036 = {name:?}")));
        let got = shown(&Wire::new(method), MODERN);
        assert_eq!(got[ALWAYS.len() + 3..], want, "method {method}");
        assert_eq!(got[..ALWAYS.len()], ALWAYS, "method {method}");
    }
    let body = Wire {
        body: Some(vec![0; 5]),
        ..Wire::new(PUT).header("Content-Type", b"a/b")
    };
    let got = shown(&body, MODERN);
    assert!(got.contains(&"30120 = size 5".to_owned()), "{got:?}");
    assert!(got.contains(&"10015 = body of 5".to_owned()), "{got:?}");
}

#[test]
fn an_older_library_gets_the_same_limits_by_its_own_options() {
    let old = shown(&Wire::new(GET), 0x07_51_00);
    assert_eq!(old[1..3], ["181 = 2", "182 = 2"], "CURLPROTO_HTTPS alone");
    assert_eq!(old[4..6], ["285 = 0", "265 = 0"]);
    // Below 7.64.0 HTTP/0.9 cannot be turned off, so a proxy's headers are kept from the half.
    let oldest = shown(&Wire::new(GET), 0x07_3d_01);
    assert_eq!(oldest[4], "265 = 1");
    assert!(!oldest.iter().any(|line| line.starts_with("285 ")));
}

#[test]
fn a_library_whose_handles_own_their_lookups_is_told_not_to_wait_for_them() {
    let sets_it = |version| shown(&Wire::new(GET), version).contains(&"322 = 1".to_owned());
    assert!(sets_it(0x08_14_00) && sets_it(0x09_00_00));
    // Before 8.20.0 the option leaves a thread behind that nothing counts.
    assert!(!sets_it(0x08_13_00) && !sets_it(MODERN));
}

#[test]
fn a_request_that_names_its_encodings_gets_the_body_as_sent() {
    let wire = Wire::new(GET).header("accept-encoding", b"zstd");
    let got = shown(&wire, MODERN);
    assert!(
        !got.iter().any(|line| line.starts_with("10102 ")),
        "{got:?}"
    );
}

#[test]
fn the_header_lines_take_libcurls_own_away() {
    let lines = |wire: &Wire| -> Vec<String> {
        let lines = header_lines(&task_of(wire)).expect("no NUL");
        lines
            .iter()
            .map(|line| line.as_c_str().to_str().expect("ASCII").to_owned())
            .collect()
    };
    assert_eq!(
        lines(&Wire::new(GET)),
        ["Expect:", "Accept:", "Content-Type:"]
    );
    let named = Wire::new(GET)
        .header("ACCEPT", b"a/b")
        .header("Content-type", b"c/d")
        .header("X-Empty", b"")
        .header("X-Blank", b" \t ")
        .header("X-Semi", b"a;");
    let want = [
        "ACCEPT: a/b",
        "Content-type: c/d",
        // libcurl takes `Name:` as an order to leave the header out.
        "X-Empty;",
        "X-Blank;",
        "X-Semi: a;",
        "Expect:",
    ];
    assert_eq!(lines(&named), want);
}

#[test]
fn one_refused_option_fails_the_call_with_nothing_sent() {
    let task = task_of(&Wire::new(PUT));
    let url = url_text(&task).expect("no NUL");
    let table = settings(&task, url.as_c_str(), MODERN, Some(b"pem"));
    for refused in 0..table.len() {
        let at = Cell::new(0);
        let set = |_: &Setting<'_>| {
            let now = at.replace(at.get() + 1);
            if now == refused { 48 } else { 0 }
        };
        let sent = send(&table, set, || panic!("nothing is sent"));
        assert_eq!(sent, Err(ErrorCode::Io), "option {refused}");
        assert_eq!(at.get(), refused + 1, "the rest is not set");
    }
    assert_eq!(send(&table, |_| 0, || 0), Ok(()));
    assert_eq!(send(&table, |_| 0, || 60), Err(ErrorCode::Tls));
}

#[test]
fn a_test_certificate_is_the_only_root() {
    let task = task_of(&Wire::new(GET));
    let url = url_text(&task).expect("no NUL");
    let table = settings(&task, url.as_c_str(), MODERN, Some(b"pem"));
    let has = |wanted: &dyn Fn(&Setting<'_>) -> bool| table.iter().any(wanted);
    assert!(has(&|s| matches!(s, Setting::Clear(option::CAPATH))));
    assert!(has(&|s| matches!(
        s,
        Setting::Certificate(option::CAINFO_BLOB, b"pem")
    )));
    assert!(has(&|s| matches!(
        s,
        Setting::Long(option::SSL_VERIFYPEER, 1)
    )));
    assert!(has(&|s| matches!(
        s,
        Setting::Long(option::SSL_VERIFYHOST, 2)
    )));
}

#[test]
fn every_curl_code_reads_as_one_of_the_wires() {
    const TLS: [i32; 16] = [
        35, 53, 54, 58, 59, 60, 64, 66, 77, 80, 82, 83, 90, 91, 98, 101,
    ];
    for code in 1..200 {
        let want = match code {
            5..=7 => ErrorCode::Connect,
            28 => ErrorCode::Timeout,
            _ if TLS.contains(&code) => ErrorCode::Tls,
            _ => ErrorCode::Io,
        };
        assert_eq!(code_of(code), want, "CURLcode {code}");
    }
}
