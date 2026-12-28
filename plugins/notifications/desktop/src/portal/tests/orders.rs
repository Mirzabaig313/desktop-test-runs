//! Random orders of an app's calls over a portal of version 1, one of version 2 and Plasma's, each
//! of which refuses, hangs, is late, loses the connection and is replaced. The calls go over the
//! bus.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use framebind_plugin_notifications::PermissionState;
use framebind_plugin_notifications::platform::testing::{TestSystem, check_random_orders};
use framebind_plugin_notifications::platform::{
    LatePost, NoticeSurface, PostAnswer, PostedNotification, Removal, SurfaceError,
    SystemAbilities, TapSink,
};
use framebind_portal::notification::testing::Clock;

use super::fake::{Desk, Got};
use super::taps::{APP_ID, startable_bus};
use super::*;

const ORDERS: u32 = 150;

/// How long after a post the notification server's number is there. A removal that is held back for
/// less loses the notification. The hold at the close has tests of its own: before a restart the
/// portal recovers, and every number is there.
const NUMBER_AFTER: Duration = Duration::from_millis(150);

struct TestDesktop {
    portal: FakePortal,
    /// The half's and the portal's. It moves only while a call waits for a time or for an answer
    /// that does not come, so no call is given up on because the machine is slow. A limit in real
    /// time would do that to the last try, which a close makes, and nobody makes it again.
    clock: Clock,
    /// The app listens for taps, so each post waits for the app's name and has an action.
    hears_taps: bool,
    /// How many posts of all orders had an action.
    actions: Arc<AtomicU32>,
}

/// The half's surface, which tells the portal of each call to it that begins. One is over before
/// the next begins: its limit of 2 s ends it before the engine gives up on it after 5.
struct WatchedSurface {
    surface: PortalSurface,
    system: Arc<TestDesktop>,
}

impl WatchedSurface {
    fn begin(&self) -> &PortalSurface {
        self.system.portal.with(|desk| desk.is_withholding = false);
        &self.surface
    }
}

impl NoticeSurface for WatchedSurface {
    fn abilities(&self) -> SystemAbilities {
        self.surface.abilities()
    }

    fn can_schedule(&self) -> bool {
        self.surface.can_schedule()
    }

    fn access(&self) -> Result<PermissionState, SurfaceError> {
        self.surface.access()
    }

    fn show(
        &self,
        id: NotificationId,
        notification: &PostedNotification<'_>,
        late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        self.begin().show(id, notification, late)
    }

    fn remove_shown(&self, ids: &[NotificationId]) -> Result<Removal, SurfaceError> {
        self.begin().remove_shown(ids)
    }

    fn remove_scheduled(&self, ids: &[NotificationId]) -> Result<(), SurfaceError> {
        self.surface.remove_scheduled(ids)
    }

    fn start_taps(&self) {
        self.surface.start_taps();
    }

    fn stop_taps(&self) {
        self.surface.stop_taps();
    }

    fn close(&self) {
        self.surface.close();
    }
}

impl TestSystem for TestDesktop {
    type Surface = WatchedSurface;

    fn surface(self: &Arc<Self>, taps: TapSink) -> WatchedSurface {
        let desktop = Desktop {
            stacks_posts: self.portal.with(|desk| desk.stacks),
            clock: self.clock.clone(),
            test_id: self.hears_taps.then_some(APP_ID),
            ..desktop_at(&self.portal.address)
        };
        let taps = Taps::on(desktop.bus.clone(), desktop.test_id, 0, false, taps);
        let surface = PortalSurface::over(notices(desktop, NAME_PREFIX, drop_panic_payload), taps);
        if self.hears_taps {
            surface.start_taps();
        }
        self.portal.know(&surface.notices);
        WatchedSurface {
            surface,
            system: Arc::clone(self),
        }
    }

    fn on_screen(&self) -> Vec<(NotificationId, String)> {
        let has_action = |got: &&Got| got.keys.contains_key("default-action");
        let count = |desk: &mut Desk| desk.added.iter().filter(has_action).count();
        let actions = u32::try_from(self.portal.with(count)).expect("few");
        self.actions.fetch_add(actions, Ordering::Relaxed);
        let screen = self.portal.screen().into_iter();
        let ids = screen.map(|(name, title)| {
            let id = name.rsplit('-').next().and_then(|id| id.parse().ok());
            (NotificationId::new(id.expect("the half's name")), title)
        });
        ids.collect()
    }

    fn scheduled(&self) -> Vec<(NotificationId, String)> {
        Vec::new()
    }

    /// What waits for an answer gets it, and something else goes wrong for some calls.
    fn disturb(&self, choice: u32) {
        const ADD_ERRORS: [&str; 4] = [
            TURNED_OFF,
            "org.example.Error",
            "org.freedesktop.portal.Error.InvalidArgument",
            "org.freedesktop.DBus.Error.Spawn.ChildExited",
        ];
        const REMOVE_ERRORS: [&str; 2] = [
            "org.example.Error",
            "org.freedesktop.DBus.Error.Spawn.ChildExited",
        ];
        let (kind, detail) = (choice % 10, choice / 10);
        self.portal.settle();
        if kind == 0 {
            self.portal.come_back();
            return;
        }
        self.portal.with(|desk| {
            desk.calls_left = Some(1 + detail % 60);
            match kind {
                1 | 2 => desk.adding = Adding::Overtaken(u64::from(detail % 950)),
                3 => desk.adding = Adding::Held,
                4 => desk.adding = Adding::Unanswered,
                5 => desk.adding = Adding::Error(ADD_ERRORS[detail as usize % 4]),
                6 => desk.adding = Adding::ThenLost,
                7 => desk.removing = Removing::Error(REMOVE_ERRORS[detail as usize % 2]),
                8 => desk.removing = Removing::Unanswered,
                _ => desk.is_frozen = true,
            }
        });
    }

    fn pass_time(&self, millis: u32) {
        self.portal.pass(millis);
        self.clock.pass(Duration::from_millis(millis.into()));
    }

    fn is_hanging(&self) -> Option<bool> {
        if let Some(hold) = self.clock.time_until_removal() {
            // Its own time and no more, or the portal would not see a hold that is too short.
            self.clock.pass(hold);
        }
        let is_withholding = self.portal.with(|desk| desk.is_withholding);
        Some(is_withholding && self.clock.is_limiting())
    }

    fn recover(&self) {
        self.portal.land_all();
    }
}

fn check(version: u32, stacks: bool) {
    assert_eq!(check_on(&TestBus::start(), version, stacks, false), 0);
}

/// Returns how many posts had an action.
fn check_on(bus: &TestBus, version: u32, stacks: bool, hears_taps: bool) -> u32 {
    let actions = Arc::new(AtomicU32::new(0));
    let made = AtomicU32::new(0);
    let make_desktop = || {
        let portal = FakePortal::serve_as(&bus.address, version, stacks);
        let clock = Clock::held();
        portal.with(|desk| {
            desk.number_after = NUMBER_AFTER;
            desk.clock = clock.clone();
        });
        made.fetch_add(1, Ordering::Relaxed);
        Arc::new(TestDesktop {
            portal,
            clock,
            hears_taps,
            actions: Arc::clone(&actions),
        })
    };
    check_random_orders(make_desktop, ORDERS);
    assert_eq!(made.load(Ordering::Relaxed), ORDERS);
    actions.load(Ordering::Relaxed)
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_order_leaves_a_removed_one_at_a_portal_of_version_1() {
    check(1, false);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_order_leaves_a_removed_one_at_a_portal_of_version_2() {
    check(2, false);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_order_leaves_a_removed_one_on_plasma() {
    check(2, true);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_order_of_an_app_that_hears_taps_leaves_one() {
    let bus = startable_bus();
    for stacks in [false, true] {
        let actions = check_on(&bus, 2, stacks, true);
        assert!(actions > ORDERS, "{actions} posts had an action");
    }
}
