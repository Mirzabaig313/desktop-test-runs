//! A tap is two checked numbers, of a notification of this plugin's alone.

use std::sync::Arc;

use framebind_core::plugin::Writer;
use framebind_notice_center::testing::{DelegateHolder, FakeCenter, FakeNotice};
use framebind_notice_center::{Notice, ShowAnswer};

use super::{App, Content, other_plugin};

const PLACE_KEY: &str = "dev.framebind.notifications.place";

/// The event of a tap.
fn tapped(id: u32, place: u32) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1).u32(id).u32(place);
    w.finish()
}

/// What the app hears of `taps`, each of which the user makes while it listens.
fn heard(app: &App, taps: &[FakeNotice]) -> Vec<Vec<u8>> {
    let log = app.driver.listen();
    app.driver.wait_for_hooks();
    for tap in taps {
        app.center.tap(tap);
    }
    let events = log.take();
    app.driver.unlisten();
    events.into_iter().map(|event| event.payload).collect()
}

fn on_screen(center: &FakeCenter) -> FakeNotice {
    center.read(|state| state.list.last().cloned().expect("one on screen"))
}

#[test]
fn a_tap_gives_its_id_and_place() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    for (id, place) in [(0, 0), (23, u32::MAX)] {
        let _show = app.show(&Content {
            place,
            ..Content::new(id, "T")
        });
        let events = heard(&app, &[on_screen(&center)]);
        assert_eq!(events, [tapped(id, place)]);
    }
}

/// The delegate is there as the half is made, so the tap that starts the app waits for it.
#[test]
fn a_tap_before_the_listener_is_kept() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    let _show = app.show(&Content {
        place: 9,
        ..Content::new(4, "T")
    });
    let left = on_screen(&center);
    let app = app.restart();
    assert_eq!(center.read(|state| state.delegate), DelegateHolder::Ours);
    center.tap(&left);
    assert_eq!(heard(&app, &[]), [tapped(4, 9)]);
}

#[test]
fn a_place_that_is_no_number_is_none() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    let _show = app.show(&Content::new(4, "T"));
    let good = on_screen(&center);
    let bad = [None, Some(u64::from(u32::MAX) + 1), Some(u64::MAX)];
    let bad = bad.map(|place| good.clone().with_number(PLACE_KEY, place));
    assert!(heard(&app, &bad).is_empty());
    assert_eq!(heard(&app, &[good]), [tapped(4, 0)]);
}

#[test]
fn a_tap_on_anothers_tells_nothing() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    let live = other_plugin(&center);
    let shown = live.show(1, true, &Notice::new("live"), || {});
    assert_eq!(shown, Ok(ShowAnswer::Shown));
    let of_live = on_screen(&center);
    let foreign = [
        "the app's own",
        "dev.framebind.notifications.24",
        "dev.framebind.notifications.01",
        "dev.framebind.notifications.",
    ];
    let mut taps = foreign.map(FakeNotice::named).to_vec();
    for tap in &mut taps {
        *tap = tap.clone().with_number(PLACE_KEY, Some(1));
    }
    taps.push(of_live);
    assert!(heard(&app, &taps).is_empty());
}

#[test]
fn a_closed_half_hears_no_tap() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    let _show = app.show(&Content::new(4, "T"));
    let log = app.driver.listen();
    app.driver.wait_for_hooks();
    app.driver.close();
    app.driver.wait_for_hooks();
    center.tap(&on_screen(&center));
    assert!(log.take().is_empty());
}
