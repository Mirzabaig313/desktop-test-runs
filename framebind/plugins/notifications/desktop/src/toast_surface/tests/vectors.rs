//! The requests of `plugins/notifications/wire-vectors.txt`, through the engine to this Windows:
//! what a valid one puts there, and that an invalid one does nothing.

use std::sync::Arc;

use framebind_core::plugin::PluginError;
use framebind_plugin_notifications::platform::testing::{engine_with_held_clock, pass_time};
use framebind_plugin_notifications::platform::{NoticeEngine, REMOVE, SCHEDULE, SHOW};
use framebind_test::plugin::half::HalfDriver;
use framebind_test::wire_vectors::{Vector, hex_field, pairs, sections, text_field};

use super::*;

const VECTORS: &str = include_str!("../../../../wire-vectors.txt");

type Engine = NoticeEngine<ToastSurface<FakeWindows>>;

fn half() -> (FakeWindows, Arc<Engine>, HalfDriver) {
    let windows = FakeWindows::new();
    let engine = Arc::new(engine_with_held_clock(|taps| {
        ToastSurface::new(windows.clone(), taps)
    }));
    let driver = HalfDriver::new(Arc::clone(&engine) as _);
    (windows, engine, driver)
}

fn method(name: &str) -> Option<u32> {
    match name {
        "show" => Some(SHOW),
        "schedule" => Some(SCHEDULE),
        "remove" => Some(REMOVE),
        _ => None,
    }
}

/// A line's value of `key`.
fn field(vector: &Vector<'_>, key: &str) -> Option<String> {
    let fields = pairs(vector.fields).expect("a vector's fields");
    let value = fields.into_iter().find(|(name, _)| *name == key)?.1;
    Some(text_field(value).expect("a vector's text"))
}

fn number(vector: &Vector<'_>, key: &str) -> Option<u32> {
    field(vector, key).map(|number| number.parse().expect("a number"))
}

/// What Windows gets of a valid show or schedule: no text at `hidden`, which is the default.
fn described(vector: &Vector<'_>) -> Notice {
    let is_hidden = field(vector, "lock").is_none_or(|lock| lock == "hidden");
    Notice {
        id: number(vector, "id").expect("an id"),
        title: field(vector, "title").expect("a title"),
        text: field(vector, "text").filter(|_| !is_hidden),
        is_silent: field(vector, "importance").as_deref() == Some("silent"),
        launch: format!(
            "1;{};{}",
            number(vector, "id").expect("an id"),
            number(vector, "place").unwrap_or(0)
        ),
    }
}

#[test]
fn a_valid_request_puts_what_it_describes() {
    let (valid, _) = sections(VECTORS).expect("the vectors");
    let (mut shows, mut schedules, mut removes) = (0, 0, 0);
    for vector in &valid {
        let Some(method) = method(vector.name) else {
            continue;
        };
        let line = vector.line;
        let (windows, engine, driver) = half();
        let ticket = driver.call(method, hex_field(vector.hex).expect("hex"));
        if method == SHOW {
            // Its answer waits for the interval, which this clock does not reach by itself.
            driver.wait_for_calls();
            pass_time(&engine, 1_250);
        }
        let answer = ticket.answer().expect(line);
        let (center, schedule) = windows.with(|state| {
            let schedule = state.schedule.clone();
            (state.center.clone(), schedule)
        });
        match method {
            SHOW => {
                shows += 1;
                assert_eq!(answer, [0], "{line}");
                assert_eq!(center, [described(vector)], "{line}");
                assert_eq!(schedule, [], "{line}");
            }
            SCHEDULE => {
                schedules += 1;
                let after = number(vector, "after").expect("a delay");
                assert_eq!(answer, [0], "{line}");
                assert_eq!(center, [], "{line}");
                assert_eq!(schedule, [(described(vector), after)], "{line}");
            }
            _ => {
                removes += 1;
                assert_eq!(answer, [], "{line}");
            }
        }
        driver.close();
        driver.wait_for_hooks();
    }
    assert_eq!((shows, schedules, removes), (11, 3, 2));
}

#[test]
fn an_invalid_request_does_nothing() {
    let (_, invalid) = sections(VECTORS).expect("the vectors");
    let (windows, _engine, driver) = half();
    let mut count = 0;
    for vector in &invalid {
        let Some(method) = method(vector.name) else {
            continue;
        };
        count += 1;
        let ticket = driver.call(method, hex_field(vector.hex).expect("hex"));
        assert_eq!(
            ticket.answer(),
            Err(PluginError::BadMessage),
            "{}",
            vector.line
        );
    }
    assert!(count > 20, "the lines are read: {count}");
    assert_eq!(windows.with(|state| state.calls.clone()), []);
    assert_eq!(windows.registry().all(), []);
    driver.close();
    driver.wait_for_hooks();
}
