//! `Https::new`'s check of the configuration: the allowed-host list and the limits.

use framebind_core::plugin::MAX_HALF_THREADS;
use framebind_test::TestApp;

use super::{allowing, make, make_in, pairs};
use crate::{
    ConfigError, DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_DEADLINE_MS, HttpsConfig, MAX_ALLOWED_HOSTS,
    MAX_BODY_BYTES, MAX_CONNECT_TIMEOUT_MS, MAX_DEADLINE_MS,
};

/// A label of `n` letters.
fn label(n: usize) -> String {
    "a".repeat(n)
}

/// A host of exactly `bytes` bytes, made of valid labels of at most 63 bytes.
fn host_of(bytes: usize) -> String {
    let mut host = String::new();
    while bytes - host.len() > 64 {
        host.push_str(&label(63));
        host.push('.');
    }
    host.push_str(&label(bytes - host.len()));
    assert_eq!(host.len(), bytes);
    host
}

/// Asserts that each entry alone is accepted.
fn assert_accepted(entries: &[&str]) {
    let mut app = TestApp::bare();
    for entry in entries {
        let made = make_in(&mut app, allowing(&[entry]));
        assert!(made.is_ok(), "{entry:?} is accepted: {made:?}");
    }
}

/// Asserts that each entry alone is refused as `BadHost`.
fn assert_bad_hosts(entries: &[&str]) {
    let mut app = TestApp::bare();
    for entry in entries {
        let made = make_in(&mut app, allowing(&[entry]));
        assert_eq!(
            made.err(),
            Some(ConfigError::BadHost),
            "{entry:?} is refused"
        );
    }
}

#[test]
fn the_default_allows_no_host_and_sets_defaults() {
    let config = HttpsConfig::default();
    assert!(config.allowed_hosts.is_empty());
    assert_eq!(config.connect_timeout_ms, DEFAULT_CONNECT_TIMEOUT_MS);
    assert_eq!(config.deadline_ms, DEFAULT_DEADLINE_MS);
    assert_eq!(config.max_body_bytes, MAX_BODY_BYTES);
    assert_eq!(make(config).err(), Some(ConfigError::NoHost));
}

#[test]
fn the_defaults_are_within_their_caps() {
    const { assert!(DEFAULT_CONNECT_TIMEOUT_MS <= MAX_CONNECT_TIMEOUT_MS) };
    const { assert!(DEFAULT_DEADLINE_MS <= MAX_DEADLINE_MS) };
    let https = make(allowing(&["api.example.com"])).expect("the defaults are accepted");
    assert_eq!(https.config.connect_timeout_ms, DEFAULT_CONNECT_TIMEOUT_MS);
    assert_eq!(https.config.deadline_ms, DEFAULT_DEADLINE_MS);
    assert_eq!(https.config.max_body_bytes, MAX_BODY_BYTES);
}

#[test]
fn an_empty_host_list_is_refused() {
    assert_eq!(make(allowing(&[])).err(), Some(ConfigError::NoHost));
}

#[test]
fn more_hosts_than_the_cap_are_refused() {
    let hosts: Vec<String> = (0..=MAX_ALLOWED_HOSTS)
        .map(|i| format!("h{i}.example"))
        .collect();
    let names: Vec<&str> = hosts.iter().map(String::as_str).collect();
    let at_cap = pairs(allowing(&names[..MAX_ALLOWED_HOSTS]));
    assert_eq!(at_cap.len(), MAX_ALLOWED_HOSTS);
    assert_eq!(
        make(allowing(&names)).err(),
        Some(ConfigError::TooManyHosts)
    );
}

#[test]
fn well_formed_hosts_are_accepted() {
    let longest_label = format!("{}.example", label(63));
    let longest_host = host_of(253);
    assert_accepted(&[
        "api.example.com",
        "localhost",
        "localhost:8443",
        "a-b.example",
        "a1.example",
        "1a.example",
        "123.example",
        "a.0xg",
        "a.example:1",
        "a.example:65535",
        &longest_label,
        &longest_host,
    ]);
}

#[test]
fn malformed_hosts_are_refused() {
    let long_label = format!("{}.example", label(64));
    let long_host = host_of(254);
    assert_bad_hosts(&[
        "",
        &long_label,
        &long_host,
        "-a.example",
        "a-.example",
        "a..example",
        ".example",
        "example.",
        ".",
        "API.example.com",
        "a_b.example",
        "a.example/",
        "a.example/path",
        " a.example",
        "a.example ",
        "bücher.example",
        "a.ex\u{0430}mple",
        "https://a.example",
        "user@a.example",
        "*.example",
    ]);
}

#[test]
fn ip_literals_are_refused() {
    assert_bad_hosts(&[
        "10.0.0.1",
        "1.2.3.4",
        "0x7f.0.0.1",
        "a.0x",
        "a.0x1f",
        "12345",
        "example.123",
        "[::1]",
        "::1",
        "[::1]:443",
    ]);
}

#[test]
fn malformed_ports_are_refused() {
    assert_bad_hosts(&[
        "a.example:0",
        "a.example:65536",
        "a.example:99999",
        "a.example:123456",
        "a.example:0443",
        "a.example:",
        "a.example:44a",
        "a.example:+443",
        "a.example:-1",
        "a.example: 443",
        "a.example:443:1",
        ":443",
    ]);
}

#[test]
fn duplicate_hosts_are_refused() {
    let cases: [&[&str]; 3] = [
        &["a.example", "a.example"],
        &["a.example", "a.example:443"],
        &["b.example", "a.example:8443", "a.example:8443"],
    ];
    for hosts in cases {
        assert_eq!(
            make(allowing(hosts)).err(),
            Some(ConfigError::BadHost),
            "{hosts:?}"
        );
    }
    assert_eq!(pairs(allowing(&["a.example", "a.example:8443"])).len(), 2);
    assert_eq!(pairs(allowing(&["a.example", "b.example"])).len(), 2);
}

#[test]
fn a_bad_entry_among_good_ones_is_refused() {
    assert_eq!(
        make(allowing(&["a.example", "10.0.0.1", "b.example"])).err(),
        Some(ConfigError::BadHost)
    );
}

#[test]
fn a_port_is_kept_only_when_named() {
    assert_eq!(
        pairs(allowing(&["a.example", "b.example:8443", "c.example:443"])),
        [
            ("a.example".to_owned(), 443),
            ("b.example".to_owned(), 8443),
            ("c.example".to_owned(), 443),
        ]
    );
}

#[test]
fn a_zero_connect_timeout_is_refused() {
    let config = HttpsConfig {
        connect_timeout_ms: 0,
        ..allowing(&["a.example"])
    };
    assert_eq!(make(config).err(), Some(ConfigError::ConnectTimeout));
}

#[test]
fn a_zero_deadline_is_refused() {
    let config = HttpsConfig {
        deadline_ms: 0,
        ..allowing(&["a.example"])
    };
    assert_eq!(make(config).err(), Some(ConfigError::Deadline));
}

#[test]
fn a_zero_body_limit_is_refused() {
    let config = HttpsConfig {
        max_body_bytes: 0,
        ..allowing(&["a.example"])
    };
    assert_eq!(make(config).err(), Some(ConfigError::BodyLimit));
}

#[test]
fn limits_over_the_caps_are_refused() {
    let over = [
        HttpsConfig {
            connect_timeout_ms: MAX_CONNECT_TIMEOUT_MS + 1,
            ..allowing(&["a.example"])
        },
        HttpsConfig {
            deadline_ms: MAX_DEADLINE_MS + 1,
            ..allowing(&["a.example"])
        },
        HttpsConfig {
            max_body_bytes: MAX_BODY_BYTES + 1,
            ..allowing(&["a.example"])
        },
    ];
    let errors: Vec<_> = over.into_iter().map(|config| make(config).err()).collect();
    assert_eq!(
        errors,
        [
            Some(ConfigError::ConnectTimeout),
            Some(ConfigError::Deadline),
            Some(ConfigError::BodyLimit),
        ]
    );
}

#[test]
fn limits_from_one_to_the_cap_are_kept() {
    for (connect, deadline, body) in [
        (1, 1, 1),
        (MAX_CONNECT_TIMEOUT_MS, MAX_DEADLINE_MS, MAX_BODY_BYTES),
    ] {
        let config = HttpsConfig {
            connect_timeout_ms: connect,
            deadline_ms: deadline,
            max_body_bytes: body,
            ..allowing(&["a.example"])
        };
        let https = make(config).expect("within the caps");
        assert_eq!(https.config.connect_timeout_ms, connect);
        assert_eq!(https.config.deadline_ms, deadline);
        assert_eq!(https.config.max_body_bytes, body);
    }
}

#[test]
fn config_errors_say_fixed_sentences() {
    let errors = [
        ConfigError::NoHost,
        ConfigError::TooManyHosts,
        ConfigError::BadHost,
        ConfigError::ConnectTimeout,
        ConfigError::Deadline,
        ConfigError::BodyLimit,
        ConfigError::Concurrency,
    ];
    let sentences: Vec<String> = errors.iter().map(ToString::to_string).collect();
    for (i, sentence) in sentences.iter().enumerate() {
        assert!(!sentence.is_empty());
        assert!(
            !sentences[..i].contains(sentence),
            "each error has its own sentence: {sentence}"
        );
    }
    let error: &dyn std::error::Error = &ConfigError::BadHost;
    assert!(error.source().is_none());
}

#[test]
fn a_concurrency_refusal_names_the_bound() {
    assert_eq!(
        ConfigError::Concurrency.to_string(),
        format!("the concurrency is not 1 to {MAX_HALF_THREADS}")
    );
}
