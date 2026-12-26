//! The lab start through the exports: what `framebind_host_create_lab` takes and refuses, and what
//! `framebind_host_lab_tick` answers, logs and flings.

use super::*;
use crate::codes::{DENSITY_COMPACT, LAB_FRAME, LAB_OFF, LAB_REST};
use crate::lab::FLINGS;

const REFUSED: &str = "lab_error=BadValue";
/// The time between the shell's ticks (`HostSession.labPeriodSeconds`).
const PERIOD_NS: i64 = 4_000_000_000;

/// What the create export's lab step made of `value` for the app of `mode`: the config, the
/// run, and the lines it logged.
fn started(mode: AppMode, value: &[u8]) -> (AppConfig, Option<LabRun>, Vec<(i32, String)>) {
    APP_MODE.set(mode);
    let config = __framebind_apple_app();
    APP_MODE.set(AppMode::Declared);
    take_lines();
    let lab = LabValue {
        utf8: value.as_ptr(),
        len: value.len(),
    };
    // SAFETY: `value` is live for the call.
    let (config, run) = unsafe { start_lab(config, Some(lab), &error_log(Some(record))) };
    (config, run, take_lines())
}

/// A lab host on `value` drawing into a fake backend, its first frames settled.
fn lab_host(value: &[u8]) -> (i64, Clock) {
    let (config, run, lines) = started(AppMode::Lab, value);
    assert!(run.is_some() && lines.is_empty(), "{lines:?}");
    let host = new_host_of(config, record);
    host_of(host).expect("a live host").set_lab(run);
    let (fake, _probe) = FakeBackend::new();
    let clock = draw_into(host, Size { w: 780, h: 1688 }, fake);
    take_lines();
    (host, clock)
}

/// The value of `key` in the one lab line logged since the last call.
fn logged(key: &str) -> i64 {
    let lines: Vec<String> = lines_of(LOG_INFO)
        .into_iter()
        .filter(|line| line.starts_with("lab "))
        .collect();
    let [line] = lines.as_slice() else {
        panic!("one lab line: {lines:?}");
    };
    line.split(' ')
        .find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("{key} in {line}"))
        .parse()
        .expect("a number")
}

#[test]
fn lab_value_opens_page_with_report_off() {
    let (config, run, lines) = started(AppMode::Lab, b"report=0,open=list");
    assert!(run.is_some());
    assert!(lines.is_empty(), "{lines:?}");
    assert!(!config.renderer().wants_frame_report());
    assert!(__framebind_apple_lab_app().renderer().wants_frame_report());
    let host = new_host_of(config, record);
    let (fake, _probe) = FakeBackend::new();
    draw_into(host, Size { w: 780, h: 1688 }, fake);
    assert!(shows(host, "Row 1"), "the List page is open");
    framebind_host_destroy(host);
}

/// The config of [`AppMode::Lab`].
fn __framebind_apple_lab_app() -> AppConfig {
    APP_MODE.set(AppMode::Lab);
    let config = __framebind_apple_app();
    APP_MODE.set(AppMode::Declared);
    config
}

#[test]
fn bad_lab_value_gets_one_refusal_line() {
    let long = [b'a'; 92];
    let values: [&[u8]; 9] = [
        b"",
        b"report",
        b"report=0,color=red",
        b"report=0,partial=1",
        b"open=list,open=text",
        b"open=nowhere",
        b"open=\xff\xfe",
        "open=l\u{0131}st".as_bytes(),
        &long,
    ];
    for value in values {
        let (config, run, lines) = started(AppMode::Lab, value);
        assert!(run.is_none(), "{}", value.escape_ascii());
        assert_eq!(
            lines,
            [(LOG_ERROR, REFUSED.to_owned())],
            "{}",
            value.escape_ascii()
        );
        assert_eq!(config.renderer(), __framebind_apple_lab_app().renderer());
    }
}

#[test]
fn a_length_past_the_limit_is_refused_unread() {
    take_lines();
    for (utf8, len) in [
        (std::ptr::dangling::<u8>(), 92),
        (std::ptr::dangling::<u8>(), usize::MAX),
        (std::ptr::null(), 5),
    ] {
        let lab = Some(LabValue { utf8, len });
        // SAFETY: a null pointer and a length past the limit are refused before a read.
        let (_, run) =
            unsafe { start_lab(__framebind_apple_lab_app(), lab, &error_log(Some(record))) };
        assert!(run.is_none());
    }
    assert_eq!(lines_of(LOG_ERROR), [REFUSED; 3]);
}

#[test]
fn an_unasking_app_gets_no_lab_start() {
    for value in [&b"report=0,open=list"[..], b"nonsense"] {
        let (config, run, lines) = started(AppMode::Declared, value);
        assert!(run.is_none());
        assert!(lines.is_empty(), "the value is not looked at: {lines:?}");
        assert_eq!(config.renderer(), __framebind_apple_app().renderer());
    }
}

#[test]
fn create_lab_starts_a_lab_host() {
    if !system_font_present() {
        return;
    }
    APP_MODE.set(AppMode::Lab);
    let create = |value: &[u8]| {
        let entries = [entry(SYSTEM_FONT.as_bytes(), FONT_PRIMARY)];
        // SAFETY: the arrays are live for the call; a null locale has a length of 0.
        unsafe {
            framebind_host_create_lab(
                entries.as_ptr(),
                1,
                std::ptr::null(),
                0,
                value.as_ptr(),
                value.len(),
                None,
            )
        }
    };
    let (lab, refused) = (create(b"report=0,open=text"), create(b"open=nowhere"));
    APP_MODE.set(AppMode::Declared);
    assert!(lab != 0 && refused != 0, "a refused value starts the app");
    assert_eq!(framebind_host_lab_tick(lab, 0), LAB_REST);
    assert_eq!(framebind_host_lab_tick(refused, 0), LAB_OFF);
    framebind_host_destroy(lab);
    framebind_host_destroy(refused);
}

#[test]
fn a_tick_without_a_lab_start_is_off() {
    assert_eq!(framebind_host_lab_tick(0, 0), LAB_OFF, "no host");
    let host = new_host();
    take_lines();
    assert_eq!(framebind_host_lab_tick(host, 0), LAB_OFF);
    assert!(take_lines().is_empty());
    framebind_host_destroy(host);
}

#[test]
fn a_tick_logs_the_line_and_moves_nothing() {
    let (host, mut clock) = lab_host(b"report=0,open=list");
    let row = first_row(host);
    assert_eq!(framebind_host_lab_tick(host, clock.next()), LAB_REST);
    let lines = take_lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let (level, line) = &lines[0];
    assert_eq!(*level, LOG_INFO);
    let numbers = line.strip_prefix("lab ").expect("the lab line");
    assert!(
        numbers.split(' ').all(|pair| pair
            .split_once('=')
            .is_some_and(|(_, value)| value.parse::<i64>().is_ok())),
        "{line}"
    );
    settle(host, &mut clock);
    assert_eq!(first_row(host), row);
    assert_eq!(framebind_host_lab_tick(host, -1), LAB_REST, "no time");
    assert!(take_lines().is_empty());
    framebind_host_destroy(host);
}

#[test]
fn flings_scroll_list_a_fixed_number_of_times() {
    let (host, mut clock) = lab_host(b"report=0,open=list_flings");
    let mut row = first_row(host);
    for fling in 0..FLINGS {
        clock.0 += PERIOD_NS;
        assert_eq!(framebind_host_lab_tick(host, clock.0), LAB_FRAME);
        assert_eq!(logged("flings"), i64::from(fling), "the line comes first");
        settle(host, &mut clock);
        let now = first_row(host);
        assert!(now > row + 10, "fling {fling}: row {row} to {now}");
        row = now;
    }
    clock.0 += PERIOD_NS;
    assert_eq!(framebind_host_lab_tick(host, clock.0), LAB_REST);
    assert_eq!(logged("flings"), i64::from(FLINGS));
    settle(host, &mut clock);
    assert_eq!(first_row(host), row, "at rest after the last");
    framebind_host_destroy(host);
}

#[test]
fn no_fling_is_spent_on_a_hidden_app() {
    let (host, mut clock) = lab_host(b"open=list_flings");
    framebind_host_foreground(host, false);
    assert_eq!(framebind_host_lab_tick(host, clock.next()), LAB_REST);
    assert_eq!(logged("flings"), 0);
    framebind_host_foreground(host, true);
    settle(host, &mut clock);
    take_lines();
    assert_eq!(framebind_host_lab_tick(host, clock.next()), LAB_FRAME);
    assert_eq!(logged("flings"), 0);
    framebind_host_destroy(host);
}

#[test]
fn flings_scroll_the_list_in_compact_density() {
    let (host, mut clock) = lab_host(b"report=0,open=list_flings");
    assert!(framebind_host_set_density(host, DENSITY_COMPACT));
    // A Mac window's size, wide enough for the sidebar.
    let (fake, _probe) = FakeBackend::new();
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 2000, h: 1400 }, Box::new(fake));
    settle(host, &mut clock);
    assert!(shows(host, "Home"), "the sidebar is open");
    let mut row = first_row(host);
    for fling in 0..FLINGS {
        clock.0 += PERIOD_NS;
        assert_eq!(framebind_host_lab_tick(host, clock.0), LAB_FRAME);
        settle(host, &mut clock);
        let now = first_row(host);
        assert!(now > row + 10, "fling {fling}: row {row} to {now}");
        row = now;
    }
    framebind_host_destroy(host);
}

/// The longest gap a run logs when a fling's frames stop for `leave`, a minute passes and
/// `come_back` brings the app back.
fn longest_after_a_minute_away(leave: fn(i64), come_back: fn(i64)) -> i64 {
    let (host, mut clock) = lab_host(b"report=0,open=list_flings");
    assert_eq!(framebind_host_lab_tick(host, clock.next()), LAB_FRAME);
    take_lines();
    for _ in 0..5 {
        assert!(framebind_host_frame(host, clock.next()), "still moving");
    }
    leave(host);
    clock.0 += 60_000_000_000;
    come_back(host);
    settle(host, &mut clock);
    framebind_host_lab_tick(host, clock.next());
    let longest_us = logged("longest_us");
    framebind_host_destroy(host);
    longest_us
}

#[test]
fn hidden_time_is_no_gap() {
    let longest_us = longest_after_a_minute_away(
        |host| framebind_host_foreground(host, false),
        |host| framebind_host_foreground(host, true),
    );
    assert!(longest_us < 1_000_000, "longest_us={longest_us}");
}

#[test]
#[expect(
    clippy::redundant_closure,
    reason = "a Rust `fn` is asked for, which an `extern \"C\"` function is not: only the closure compiles"
)]
fn time_without_a_layer_is_no_gap() {
    let longest_us = longest_after_a_minute_away(
        |host| framebind_host_detach_layer(host),
        |host| {
            let (fake, _probe) = FakeBackend::new();
            host_of(host)
                .expect("a live host")
                .attach_backend(Size { w: 780, h: 1688 }, Box::new(fake));
        },
    );
    assert!(longest_us < 1_000_000, "longest_us={longest_us}");
}

#[test]
fn a_lab_start_adds_no_heap_at_rest() {
    let (host, mut clock) = lab_host(b"report=0,open=list");
    for _ in 0..60 {
        let now = clock.next();
        let mut wanted = true;
        let ops = heap::ops_here(|| wanted = framebind_host_frame(host, now));
        assert_eq!((wanted, ops), (false, 0));
        assert_eq!(framebind_host_next_deadline_ns(host), -1);
    }
    framebind_host_destroy(host);
}
