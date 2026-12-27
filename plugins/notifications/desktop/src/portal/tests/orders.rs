//! Random orders of an app's calls over a portal of version 1, one of version 2 and Plasma's, each
//! of which refuses, hangs, is late, loses the connection and is replaced. The calls go over the
//! bus. The engine's checks are those of every half's.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use framebind_plugin_notifications::platform::testing::{TestSystem, check_random_orders};
use framebind_plugin_notifications::platform::{NoticeSurface, TapSink};

use super::fake::{Desk, Got};
use super::taps::{APP_ID, startable_bus};
use super::*;

/// How many orders each portal gets.
const ORDERS: u32 = 150;

/// How long a removal is held back, and how soon the notification server's number is there. The
/// first is counted from the portal's answer, so it is the longer one on a slow machine too.
const HOLD_MS: u32 = 3;
const NUMBER_AFTER: Duration = Duration::from_millis(2);

/// How long a call waits, in turn. While 25 ms pass here the engine's clock runs for longer than it
/// waits for a call, so it gives up first; at 8 ms the call does.
const BOUNDS_MS: [u32; 2] = [8, 25];

/// A desktop with its portal, for one order.
struct TestDesktop {
    portal: FakePortal,
    bound_ms: u32,
    /// The app listens for taps, so each post waits for the app's name and has an action.
    hears_taps: bool,
    /// How many posts of all orders had an action.
    actions: Arc<AtomicU32>,
}

impl TestSystem for TestDesktop {
    type Surface = PortalSurface;

    fn surface(self: &Arc<Self>, taps: TapSink) -> PortalSurface {
        let desktop = Desktop {
            stacks_posts: self.portal.with(|desk| desk.stacks),
            bound_ms: self.bound_ms,
            hold_ms: HOLD_MS,
            test_id: self.hears_taps.then_some(APP_ID),
            ..desktop_at(&self.portal.address)
        };
        let taps = Taps::on(desktop.bus.clone(), desktop.test_id, 0, false, taps);
        let surface = PortalSurface::over(notices(desktop, NAME_PREFIX, drop_panic_payload), taps);
        if self.hears_taps {
            surface.start_taps();
        }
        self.portal.know(&surface.notices);
        surface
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
    }

    fn recover(&self) {
        self.portal.land_all();
    }
}

fn check(version: u32, stacks: bool) {
    assert_eq!(check_on(&TestBus::start(), version, stacks, false), 0);
}

/// How many posts had an action.
fn check_on(bus: &TestBus, version: u32, stacks: bool, hears_taps: bool) -> u32 {
    let actions = Arc::new(AtomicU32::new(0));
    let made = AtomicU32::new(0);
    let make_desktop = || {
        let portal = FakePortal::serve_as(&bus.address, version, stacks);
        portal.with(|desk| desk.number_after = NUMBER_AFTER);
        let number = made.fetch_add(1, Ordering::Relaxed) as usize;
        Arc::new(TestDesktop {
            portal,
            bound_ms: BOUNDS_MS[number % BOUNDS_MS.len()],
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
