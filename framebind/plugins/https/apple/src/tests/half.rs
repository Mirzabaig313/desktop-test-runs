//! The half as the host sees it: its channel, its concurrency, its constants against their
//! Kotlin twins, and the allowed hosts read from the app's bundle.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use framebind_core::plugin::{MAX_HALF_THREADS, PlatformHalf, PluginError};
use framebind_plugin_https::platform::SEND;
use framebind_plugin_https::{CHANNEL, ConfigError};
use framebind_test::plugin::half::HalfDriver;

use super::fake::Fake;
use super::{Running, vector, vector_half};
use crate::engine::TaskEnd;
use crate::half::{ALLOWED_HOSTS_INFO_KEY, HostSource, HttpsHalf};
use crate::{DEFAULT_CONCURRENCY, MAX_CONCURRENCY};

/// The code of a refused request.
const REFUSED: i32 = 6;

/// A half whose allowed hosts come from `value`, read through a reader that counts its reads.
fn reading(fake: &Arc<Fake>, value: Option<&'static str>) -> (Arc<HttpsHalf>, Arc<AtomicUsize>) {
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&reads);
    let read = Box::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        value.map(str::to_owned)
    });
    let half = HttpsHalf::with_parts(
        HostSource::Read(read),
        DEFAULT_CONCURRENCY,
        Fake::opener(fake),
    );
    (Arc::new(half), reads)
}

#[test]
fn an_info_plist_without_the_key_refuses_calls() {
    for value in [
        None,
        Some(""),
        Some("api.example.com, api.example.com:8443"),
    ] {
        let fake = Fake::new();
        let (half, reads) = reading(&fake, value);
        for id in 0..2 {
            let call = Running::send(&half, id, vector("request-get-no-body"));
            assert_eq!(call.code(), REFUSED, "{value:?}");
        }
        assert_eq!(reads.load(Ordering::SeqCst), 1, "the bundle is read once");
        assert_eq!(fake.started(), 0, "no task started");
        assert_eq!(fake.opens(), Vec::<usize>::new(), "no session was opened");
    }
}

#[test]
fn an_info_plist_value_sets_the_allowed_hosts() {
    let fake = Fake::new();
    let (half, reads) = reading(&fake, Some("api.example.com:8443,other.example.com"));
    assert_eq!(
        reads.load(Ordering::SeqCst),
        0,
        "nothing is read before the first call"
    );
    let call = Running::send(&half, 1, vector("request-port"));
    let task = fake.wait_started(1);
    fake.respond(task, 200, &[], 0);
    fake.end(task, TaskEnd::Finished);
    assert!(call.answer().is_ok());
    let call = Running::send(&half, 2, vector("request-get-no-body"));
    assert_eq!(call.code(), REFUSED, "port 443 is not in the value");
}

#[test]
fn the_channel_is_the_rust_halfs() {
    let fake = Fake::new();
    let (half, _) = reading(&fake, None);
    let channel = half.channel();
    assert_eq!(channel.name(), CHANNEL.name());
    assert_eq!(channel.is_sensitive(), CHANNEL.is_sensitive());
    assert_eq!(channel.message_limit(), CHANNEL.message_limit());
    assert_eq!(half.concurrency(), DEFAULT_CONCURRENCY);
}

#[test]
fn the_half_runs_under_the_driver() {
    let (fake, half) = vector_half();
    let driver = HalfDriver::new(half);
    let answered = driver.call(SEND, vector("request-get-no-body"));
    let task = fake.wait_started(1);
    fake.respond(task, 200, &[], 0);
    fake.end(task, TaskEnd::Finished);
    assert!(answered.answer().is_ok(), "the reply arrives");

    let cancelled = driver.call(SEND, vector("request-get-no-body"));
    let task = fake.wait_started(2);
    driver.cancel(&cancelled);
    driver.wait_for_hooks();
    driver.wait_for_calls();
    assert_eq!(fake.cancels(), vec![task], "the half's cancel ran");
    assert_eq!(cancelled.try_answer(), None);

    driver.close();
    driver.wait_for_hooks();
    assert_eq!(fake.closes(), 1, "the half's close ran");
}

/// The value of `const val <name> = <value>` in the Kotlin half's `HttpsPlugin.kt`.
fn kotlin_constant(name: &str) -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../android/src/main/java/dev/framebind/plugin/https/HttpsPlugin.kt");
    let text = fs::read_to_string(&file).expect("the Kotlin half is beside the crate");
    let needle = format!("const val {name} = ");
    text.lines()
        .find_map(|line| line.trim().strip_prefix(needle.as_str()))
        .unwrap_or_else(|| panic!("no Kotlin constant {name}"))
        .trim_matches('"')
        .to_owned()
}

#[test]
fn the_constants_equal_their_kotlin_twins() {
    assert_eq!(
        kotlin_constant("DEFAULT_CONCURRENCY"),
        DEFAULT_CONCURRENCY.to_string()
    );
    assert_eq!(
        kotlin_constant("MAX_CONCURRENCY"),
        MAX_CONCURRENCY.to_string()
    );
    assert_eq!(
        kotlin_constant("ALLOWED_HOSTS_META_DATA"),
        ALLOWED_HOSTS_INFO_KEY
    );
    assert_eq!(
        MAX_CONCURRENCY, MAX_HALF_THREADS,
        "the host runs at most this many"
    );
}

#[test]
fn a_concurrency_outside_one_to_eight_is_refused() {
    let fake = Fake::new();
    let hosts = ["api.example.com"];
    for concurrency in [0, MAX_CONCURRENCY + 1, usize::MAX] {
        let made = HttpsHalf::with_hosts(&hosts, concurrency, Fake::opener(&fake));
        assert_eq!(made.err(), Some(ConfigError::Concurrency), "{concurrency}");
    }
    for concurrency in [1, DEFAULT_CONCURRENCY, MAX_CONCURRENCY] {
        let half = HttpsHalf::with_hosts(&hosts, concurrency, Fake::opener(&fake))
            .unwrap_or_else(|e| panic!("{concurrency} is accepted: {e}"));
        assert_eq!(half.concurrency(), concurrency);
    }
}

#[test]
fn the_hosts_are_checked_before_the_concurrency() {
    let fake = Fake::new();
    let empty = HttpsHalf::with_hosts(&[], 0, Fake::opener(&fake));
    assert_eq!(empty.err(), Some(ConfigError::NoHost));
    let bad = HttpsHalf::with_hosts(&["127.0.0.1"], 9, Fake::opener(&fake));
    assert_eq!(bad.err(), Some(ConfigError::BadHost));
}

#[test]
fn an_allowed_list_half_reaches_its_hosts_only() {
    let fake = Fake::new();
    let half = HttpsHalf::with_hosts(&["api.example.com"], 1, Fake::opener(&fake))
        .expect("a listed host and a concurrency of 1");
    let half = Arc::new(half);
    let call = Running::send(&half, 1, vector("request-get-no-body"));
    let task = fake.wait_started(1);
    fake.respond(task, 200, &[], 0);
    fake.end(task, TaskEnd::Finished);
    assert!(call.answer().is_ok());
    let call = Running::send(&half, 2, vector("request-port"));
    assert_eq!(call.code(), REFUSED, "port 8443 is not listed");
    assert_eq!(fake.opens(), vec![1], "the session gets the concurrency");
}

/// Checks that every call to `half` is answered `Missing`, whatever it asks.
fn assert_unavailable(half: HttpsHalf) {
    let driver = HalfDriver::new(Arc::new(half));
    for (method, payload) in [
        (SEND, vector("request-get-no-body")),
        (SEND, vec![0]),
        (SEND + 1, vec![]),
    ] {
        let answer = driver.call(method, payload).answer();
        assert_eq!(answer, Err(PluginError::Missing), "method {method}");
    }
    driver.close();
    driver.wait_for_hooks();
}

#[test]
fn a_half_with_no_session_answers_missing() {
    let half = HttpsHalf::with_hosts(&["api.example.com"], 1, None);
    assert_unavailable(half.expect("a listed host and a concurrency of 1"));
}

#[cfg(not(target_vendor = "apple"))]
#[test]
fn off_apple_every_call_is_missing() {
    let half = HttpsHalf::new(&["api.example.com"], DEFAULT_CONCURRENCY);
    assert_unavailable(half.expect("a listed host"));
    assert_unavailable(HttpsHalf::from_info_plist(DEFAULT_CONCURRENCY));
    let refused = HttpsHalf::new(&[], DEFAULT_CONCURRENCY);
    assert_eq!(refused.err(), Some(ConfigError::NoHost), "the same checks");
}

/// The crate's `[features]` table, as `Cargo.toml` writes it.
fn features_table() -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let text = fs::read_to_string(&file).expect("the crate's manifest");
    let start = text.find("\n[features]\n").expect("a [features] table");
    let table = &text[start + 1..];
    let end = table[1..].find("\n[").map_or(table.len(), |at| at + 1);
    table[..end].to_owned()
}

#[test]
fn the_test_only_trust_is_off_by_default() {
    let table = features_table();
    assert!(table.contains("\nlab-anchor = []"), "{table}");
    assert!(
        !table.lines().any(|line| line.starts_with("default")),
        "no default feature: {table}"
    );
}

#[cfg(target_vendor = "apple")]
#[test]
fn a_bundle_without_the_key_refuses_every_call() {
    // A test binary has no `Info.plist`, so its main bundle has no such key.
    assert_eq!(crate::session::info_plist_hosts(), None);
    let half = Arc::new(HttpsHalf::from_info_plist(DEFAULT_CONCURRENCY));
    let call = Running::send(&half, 1, vector("request-get-no-body"));
    assert_eq!(call.code(), REFUSED);
}
