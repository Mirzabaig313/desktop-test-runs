use framebind_host::panic_hook::panic_line;

use super::*;
use crate::codes::{LOG_ERROR, LOG_INFO};
use crate::test_support::{process_sink_address, record, recorder, take_lines, with_process_sink};

#[test]
fn the_sink_passes_fixed_lines() {
    take_lines();
    emit(recorder(), LOG_INFO, "fonts=1");
    emit(recorder(), LOG_ERROR, "render_error=SurfaceLost");
    emit(recorder(), LOG_INFO, "");
    assert_eq!(
        take_lines(),
        vec![
            (LOG_INFO, "fonts=1".to_owned()),
            (LOG_ERROR, "render_error=SurfaceLost".to_owned()),
            (LOG_INFO, String::new()),
        ]
    );
}

#[test]
fn a_missing_sink_drops_lines() {
    take_lines();
    emit(None, LOG_INFO, "fonts=1");
    let info = info_log(None);
    let errors = error_log(None);
    info("metal=apple9");
    errors("panic=x");
    assert!(take_lines().is_empty());
}

#[test]
fn the_logs_carry_their_level() {
    take_lines();
    info_log(recorder())("metal=apple9");
    error_log(recorder())("font_error=BadEntry");
    assert_eq!(
        take_lines(),
        vec![
            (LOG_INFO, "metal=apple9".to_owned()),
            (LOG_ERROR, "font_error=BadEntry".to_owned()),
        ]
    );
}

#[test]
fn the_panic_line_goes_to_the_sink_as_an_error() {
    take_lines();
    write_panic_line(recorder(), &panic_line(Some(("ffi/mod.rs", 42))));
    assert_eq!(
        take_lines(),
        vec![(LOG_ERROR, "panic_at=ffi/mod.rs:42".to_owned())]
    );
    write_panic_line(None, &panic_line(Some(("a.rs", 1))));
    assert!(take_lines().is_empty());
}

#[test]
fn the_process_sink_serves_the_guard_and_the_hook() {
    take_lines();
    with_process_sink(record, || {
        process_error("panic=entry");
        panic_sink(&panic_line(Some(("b.rs", 7))));
    });
    assert_eq!(
        take_lines(),
        vec![
            (LOG_ERROR, "panic=entry".to_owned()),
            (LOG_ERROR, "panic_at=b.rs:7".to_owned()),
        ]
    );
}

#[test]
fn a_null_callback_keeps_the_earlier_sink() {
    take_lines();
    with_process_sink(record, || {
        adopt_process_sink(None);
        process_error("panic=entry");
    });
    assert_eq!(take_lines(), vec![(LOG_ERROR, "panic=entry".to_owned())]);
    let before = process_sink_address();
    with_process_sink(record, || {});
    assert_eq!(
        process_sink_address(),
        before,
        "the earlier callback is put back"
    );
}
