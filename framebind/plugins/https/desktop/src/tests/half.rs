//! The half's own contract: its constructor, its channel, a stack that cannot be used, and its
//! `Debug`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use framebind_core::plugin::{MAX_HALF_THREADS, PlatformHalf, PluginError};
use framebind_plugin_https::platform::SEND;
use framebind_plugin_https::{CHANNEL, ConfigError};
use framebind_test::plugin::half::HalfDriver;

use super::{Fake, GET, PLATFORM_STORES, VECTOR_HOSTS, Wire, code, half_on, half_over};
use crate::MAX_CONCURRENCY;
use crate::engine::{Stack, Transfer};
use crate::half::HttpsHalf;

#[test]
fn a_bad_configuration_is_refused_before_anything_loads() {
    let refused = |hosts: &[&str], concurrency| {
        HttpsHalf::with_stack(
            hosts,
            concurrency,
            |_| panic!("the stack is not loaded"),
            Box::new(|| false),
        )
        .expect_err("refused")
    };
    assert_eq!(refused(&[], 2), ConfigError::NoHost);
    assert_eq!(refused(&["10.0.0.1"], 2), ConfigError::BadHost);
    assert_eq!(refused(&["http://a.example"], 2), ConfigError::BadHost);
    assert_eq!(refused(&["a.example"; 17], 2), ConfigError::TooManyHosts);
    assert_eq!(refused(&["a.example"], 0), ConfigError::Concurrency);
    assert_eq!(
        refused(&["a.example"], MAX_CONCURRENCY + 1),
        ConfigError::Concurrency
    );
}

#[test]
fn its_channel_is_the_rust_halfs() {
    let half = half_over(&Fake::no_content(), &VECTOR_HOSTS);
    let channel = half.channel();
    assert_eq!(channel.name(), CHANNEL.name());
    assert!(channel.is_sensitive());
    assert_eq!(channel.message_limit(), CHANNEL.message_limit());
    assert_eq!(half.concurrency(), 2);
    assert_eq!(MAX_CONCURRENCY, MAX_HALF_THREADS);
}

#[test]
fn another_method_is_unknown() {
    let fake = Fake::no_content();
    let driver = HalfDriver::new(half_over(&fake, &VECTOR_HOSTS));
    let answer = driver.call(1, Wire::new(GET).encode()).answer();
    assert_eq!(answer, Err(PluginError::UnknownMethod));
    assert_eq!(fake.started(), 0);
}

#[test]
fn without_a_library_every_call_is_missing() {
    let driver = HalfDriver::new(half_on(Stack::Missing, &VECTOR_HOSTS, || false));
    let answer = driver.call(SEND, Wire::new(GET).encode()).answer();
    assert_eq!(answer, Err(PluginError::Missing));
}

#[test]
fn the_variable_set_at_the_load_refuses_for_good() {
    // Unset again by the time of the call.
    let driver = HalfDriver::new(half_on(Stack::KeyLog, &VECTOR_HOSTS, || false));
    for _ in 0..2 {
        let call = driver.call(SEND, Wire::new(GET).encode());
        assert_eq!(code(&call), PLATFORM_STORES);
    }
}

#[test]
fn the_variable_set_after_the_load_refuses_each_call_while_it_is_set() {
    let fake = Fake::no_content();
    let set = Arc::new(AtomicBool::new(false));
    let read = Arc::clone(&set);
    let stack = Stack::Ready(Arc::clone(&fake) as Arc<dyn Transfer>);
    let driver = HalfDriver::new(half_on(stack, &VECTOR_HOSTS, move || {
        read.load(Ordering::SeqCst)
    }));
    let send = || driver.call(SEND, Wire::new(GET).encode());
    assert!(send().answer().is_ok());
    set.store(true, Ordering::SeqCst);
    assert_eq!(code(&send()), PLATFORM_STORES);
    assert_eq!(code(&send()), PLATFORM_STORES);
    assert_eq!(fake.started(), 1, "nothing was sent while it is set");
    set.store(false, Ordering::SeqCst);
    assert!(send().answer().is_ok(), "calls work again once it is unset");
}

#[test]
fn debug_shows_no_host() {
    let half = half_over(&Fake::no_content(), &VECTOR_HOSTS);
    let shown = format!("{half:?}");
    assert!(shown.contains("concurrency"), "{shown}");
    assert!(!shown.contains("example"), "{shown}");
    let mut wire = Wire::new(GET).header("X-A", b"value-text");
    wire.path = "/path-text".to_owned();
    let shown = format!("{:?}", super::task_of(&wire));
    for hidden in ["value-text", "path-text", "example"] {
        assert!(!shown.contains(hidden), "{shown}");
    }
}
