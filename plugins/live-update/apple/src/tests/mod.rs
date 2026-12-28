use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_core::plugin::{PluginError, Writer};
use framebind_notice_center::testing::{self, FakeCenter};
use framebind_plugin_live_update::platform::{END, END_ALL, SHOW};
use framebind_test::plugin::half::{CallTicket, HalfDriver};

use crate::half::LiveUpdateHalf;
use crate::notice::{LiveOwner, NAMES};
use crate::surface::AppleSurface;
use fake::FakeActivities;

mod activity;
pub(crate) mod fake;
mod half;
mod header;
mod logging;
mod notice;
mod vectors;

/// Only stops a hang: every wait ends by the event it waits for.
pub(crate) const LONG: Duration = Duration::from_secs(10);

/// A panic of another test thread does not hide this one's result.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn surface(
    center: &Arc<FakeCenter>,
    activities: Option<&Arc<FakeActivities>>,
    wait: Duration,
) -> AppleSurface {
    let notices = testing::notices(center, NAMES, Arc::new(LiveOwner), wait);
    let notices = notices.expect("the center's one plugin");
    let activities = activities.map(|activities| Arc::clone(activities) as _);
    AppleSurface::new(notices, activities).with_shim_wait(wait)
}

fn driver_within(
    center: &Arc<FakeCenter>,
    activities: Option<&Arc<FakeActivities>>,
    wait: Duration,
) -> HalfDriver {
    let half = LiveUpdateHalf::with_surface(Some(surface(center, activities, wait)));
    HalfDriver::new(Arc::new(half))
}

fn driver(center: &Arc<FakeCenter>, activities: Option<&Arc<FakeActivities>>) -> HalfDriver {
    driver_within(center, activities, LONG)
}

const HIDDEN: &[u8] = &[0];
/// `ShownUnlessUserHidesContent` with the public title "P".
const UNLESS_HIDDEN: &[u8] = &[1, 1, 1, 0, 0, 0, b'P'];
const SHOWN: &[u8] = &[2];

/// Every field: the title "T", the text "B", the chip text "C", progress 40 of 100 and a countdown
/// of 5,000 ms.
fn full(id: u32, lock_screen: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(id).str("T").some().str("B").some().str("C");
    w.u8(2).u32(40).u32(100).some().u32(5_000);
    let mut payload = w.finish();
    payload.extend_from_slice(lock_screen);
    payload.extend_from_slice(&120_000_u32.to_le_bytes());
    payload
}

fn end_all(driver: &HalfDriver) -> CallTicket {
    driver.call(END_ALL, Vec::new())
}

/// An end behind the show has the engine answer it at once, where it else waits for the update
/// interval.
fn show_reply(driver: &HalfDriver, payload: Vec<u8>) -> Vec<u8> {
    let id = payload[..4].to_vec();
    let show = driver.call(SHOW, payload);
    let end = driver.call(END, id);
    let reply = show.answer().expect("the show is answered");
    assert_eq!(end.answer(), Ok(Vec::new()));
    reply
}

fn post(driver: &HalfDriver, payload: Vec<u8>) -> CallTicket {
    let show = driver.call(SHOW, payload);
    driver.wait_for_calls();
    show
}

fn answer(driver: &HalfDriver, method: u32, payload: Vec<u8>) -> Result<Vec<u8>, PluginError> {
    driver.call(method, payload).answer()
}
