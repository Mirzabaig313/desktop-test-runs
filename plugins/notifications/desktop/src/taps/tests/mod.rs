//! What a call to the app's name reaches, over messages and over a private bus, and when the thread
//! and its connection are there.
//!
//! The tests that need `dbus-daemon` are ignored by default, as those of `portal`.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;

use framebind_plugin_notifications::platform::{
    LatePost, NoticeEngine, NoticeSurface, PostAnswer, PostedNotification, Removal, SurfaceError,
    SystemAbilities, TAPPED, TapSink,
};
use framebind_plugin_notifications::{NotificationId, PermissionState};
use framebind_portal::Connection;
use framebind_portal::notification::testing::{desktop, notices};
use framebind_portal::{Bus, drive};
use framebind_test::plugin::half::{HalfDriver, SentEvent};
use futures_lite::FutureExt;
use zbus::Address;
use zbus::Variant;
use zbus::message::Message;

use super::line::object_path;
use super::{ACTION, Shared, Taps, drop_panic_payload};
use crate::half::NotificationsHalf;
use crate::portal::PortalSurface;
use crate::portal::tests::fixture;

mod calls;
mod names;
mod threads;

use fixture::{Peer, TestBus, bounded};

const APPLICATION: &str = "org.freedesktop.Application";

/// The app's id in these tests. Its `-` is an `_` in the path.
const APP_ID: &str = "org.example.My-App";

/// The body of an `ActivateAction`: the action, its targets and what the desktop sends along.
type TapBody = (&'static str, Vec<Variant<'static>>, Along);
type Along = HashMap<&'static str, Variant<'static>>;

/// A call of `action` with the one target `target` and nothing sent along.
pub(crate) fn tap_body(action: &'static str, target: impl Into<Variant<'static>>) -> TapBody {
    (action, vec![target.into()], Along::new())
}

/// Taps a notification of the app `app_id` as a desktop does over `desktop`, and gives the answer.
pub(crate) fn call_app(
    desktop: &Connection,
    app_id: &str,
    body: &TapBody,
) -> zbus::Result<Message> {
    let interface = Some(APPLICATION);
    let path = object_path(app_id);
    let call = desktop.call_method(Some(app_id), path, interface, "ActivateAction", body);
    bounded(call.or(drive(desktop)))
}

/// Taps notification `id`, which leads to `place`: whether the app took it.
fn tap(desktop: &Peer, id: u32, place: u32) -> bool {
    let body = tap_body(ACTION, (id, place));
    call_app(desktop.connection(), APP_ID, &body).is_ok()
}

/// The event of a tap.
fn told(id: u32, place: u32) -> SentEvent {
    let mut payload = vec![1];
    payload.extend(id.to_le_bytes());
    payload.extend(place.to_le_bytes());
    SentEvent::new(TAPPED, payload)
}

/// A bus with a service file for the app, whose program does nothing.
fn startable_bus() -> TestBus {
    TestBus::that_starts_for(APP_ID, |_| "/bin/false".to_owned())
}

/// The app: its half, and what the half shares with the thread.
struct App {
    driver: HalfDriver,
    shared: Arc<Shared>,
}

impl Deref for App {
    type Target = HalfDriver;

    fn deref(&self) -> &HalfDriver {
        &self.driver
    }
}

/// The app over `taps`.
fn app_over(address: &Address, taps: impl FnOnce(TapSink) -> Taps) -> App {
    let mut shared = None;
    let engine = NoticeEngine::new(|sink| {
        let desktop = desktop(Bus::At(address.clone()), "app");
        let taps = taps(sink);
        shared = Some(Arc::clone(&taps.shared));
        PortalSurface::over(notices(desktop, "test", drop_panic_payload), taps)
    });
    App {
        driver: HalfDriver::new(Arc::new(NotificationsHalf::over(Some(engine)))),
        shared: shared.expect("the engine makes its surface"),
    }
}

/// The app, started by the user, which looks for a lost bus after `first_wait_ms`.
fn driver_at(address: &Address, first_wait_ms: u32) -> App {
    let bus = Bus::At(address.clone());
    app_over(address, |sink| {
        Taps::on(bus, Some(APP_ID), first_wait_ms, false, sink)
    })
}

fn driver(bus: &TestBus) -> App {
    driver_at(&bus.address, 1_000)
}

/// Whether the app says that it is told of taps. While it listens this waits for the bus.
fn tells(app: &App) -> bool {
    app.shared.can_tell()
}

/// A half's surface with nothing behind it.
struct Nothing;

impl NoticeSurface for Nothing {
    fn abilities(&self) -> SystemAbilities {
        SystemAbilities::none()
    }

    fn access(&self) -> Result<PermissionState, SurfaceError> {
        Err(SurfaceError::Failed)
    }

    fn show(
        &self,
        _id: NotificationId,
        _notification: &PostedNotification<'_>,
        _late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        Err(SurfaceError::Failed)
    }

    fn remove_shown(&self, _ids: &[NotificationId]) -> Result<Removal, SurfaceError> {
        Ok(Removal::Done)
    }

    fn remove_scheduled(&self, _ids: &[NotificationId]) -> Result<(), SurfaceError> {
        Ok(())
    }
}

/// A sink whose engine is gone, for a surface that nobody taps.
pub(crate) fn unheard_sink() -> TapSink {
    let mut kept = None;
    drop(NoticeEngine::new(|sink| {
        kept = Some(sink);
        Nothing
    }));
    kept.expect("the engine makes one")
}
