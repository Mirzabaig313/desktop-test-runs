//! What the app may do, what the system can do, and the page in its settings.

use std::sync::Arc;
use std::time::Duration;

use framebind_core::plugin::PluginError;
use framebind_notice_center::testing::{Asked, DelegateHolder, FakeCenter};
use framebind_plugin_notifications::platform::{ABILITIES, ACCESS, OPEN_SETTINGS, REQUEST_ACCESS};

use super::{App, Content, DONE, TAKEN, is_failure};

/// The codes of `plugins/permission-states.txt`.
const GRANTED: &[u8] = &[1];
const DENIED: &[u8] = &[2];
const BLOCKED: &[u8] = &[3];

/// The version, and then: never hides one on a locked screen, schedules, tells a tap when `taps`,
/// reports a refusal, and asks.
fn abilities(taps: bool) -> Result<Vec<u8>, PluginError> {
    Ok(vec![1, 0, 1, u8::from(taps), 1, 1])
}

#[test]
fn each_status_reads_as_its_state() {
    for (status, expected) in [
        (0, DENIED),
        (1, BLOCKED),
        (2, GRANTED),
        (3, GRANTED),
        (4, GRANTED),
        (5, BLOCKED),
    ] {
        let center = Arc::new(FakeCenter::with(|state| state.status = status));
        let access = App::on(&center).answer(ACCESS, Vec::new());
        assert_eq!(access.as_deref(), Ok(expected), "status {status}");
    }
}

#[test]
fn an_open_dialog_holds_no_clear() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.holds = Some(Asked::Authorization);
        state.status = 0;
    }));
    let app = App::on(&center);
    let request = app.call(REQUEST_ACCESS, Vec::new());
    assert_eq!(app.clear(), DONE);
    assert_eq!(request.try_answer(), None, "the user has not answered");
    assert!(center.read(|state| state.asked_for_sound));
    center.read(|state| state.status = 2);
    center.release();
    assert_eq!(request.answer().as_deref(), Ok(GRANTED));
}

#[test]
fn a_dialog_that_goes_unanswered_fails() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.holds = Some(Asked::Authorization);
    }));
    let app = App::on(&center);
    let request = app.call(REQUEST_ACCESS, Vec::new());
    app.driver.wait_for_calls();
    center.drop_held();
    assert!(is_failure(&request.answer()));
}

#[test]
fn an_apps_own_delegate_turns_the_ability_off() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    assert_eq!(app.answer(ABILITIES, Vec::new()), abilities(true));
    // The app sets its own after the half was made.
    center.read(|state| state.delegate = DelegateHolder::App);
    assert_eq!(app.answer(ABILITIES, Vec::new()), abilities(false));
    assert_eq!(app.schedule(&Content::new(1, "T")).as_deref(), TAKEN);
    assert_eq!(
        center.read(|state| state.delegate),
        DelegateHolder::App,
        "it stays"
    );
}

/// What cannot be found out is said not to be so.
#[test]
fn a_busy_main_thread_turns_the_ability_off() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.holds = Some(Asked::Delegate);
    }));
    let app = App::within(&center, Duration::from_millis(1));
    assert_eq!(app.answer(ABILITIES, Vec::new()), abilities(false));
    let _show = app.show(&Content::new(1, "T"));
    assert_eq!(app.on_screen(), ["T"], "and holds up no show");
}

#[test]
fn an_iphone_has_a_page_and_a_mac_none() {
    for has_page in [true, false] {
        let center = Arc::new(FakeCenter::with(|state| state.has_settings_page = has_page));
        let opened = App::on(&center).answer(OPEN_SETTINGS, Vec::new());
        assert_eq!(opened, Ok(vec![u8::from(has_page)]));
    }
    let center = Arc::new(FakeCenter::with(|state| {
        state.holds = Some(Asked::Settings);
    }));
    let app = App::within(&center, Duration::from_millis(1));
    assert!(is_failure(&app.answer(OPEN_SETTINGS, Vec::new())));
}
