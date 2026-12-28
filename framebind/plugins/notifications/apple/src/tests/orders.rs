//! Random orders of an app's calls over three notification centers, each of which refuses, is
//! silent, is late and ignores removals, with the app in front and behind. The checks are those of
//! every half's.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use framebind_notice_center::testing::{Asked, FakeCenter, FakeNotice, PostAnswer};
use framebind_plugin_notifications::NotificationId;
use framebind_plugin_notifications::platform::TapSink;
use framebind_plugin_notifications::platform::testing::{TestSystem, check_random_orders};

use super::surface;
use crate::surface::AppleSurface;

/// How long a call waits for the center, in real time.
const WAIT: Duration = Duration::from_millis(3);

/// How a center brings a notification on screen, and what comes due by itself.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// It is there as the post is answered, so a removal is one for certain.
    Prompt,
    /// It is up to 900 ms on its way, in neither list, so a removal can only be asked for.
    Late,
    /// The same, and the time of a scheduled one comes often.
    ComesDue,
}

/// A device, for one order.
struct Device {
    kind: Kind,
    center: Arc<FakeCenter>,
    /// How many runs of the app there were.
    runs: AtomicU32,
}

impl Device {
    fn new(kind: Kind) -> Arc<Device> {
        Arc::new(Device {
            kind,
            center: Arc::new(FakeCenter::new()),
            runs: AtomicU32::new(0),
        })
    }

    /// The center is as at the start, and answers what it held back.
    fn settle(&self) {
        self.center.read(|state| {
            state.status = 2;
            state.post_answer = PostAnswer::Posted;
            state.removals_ignored = 0;
            state.delivery_ms = 0;
            state.takes_posts_late = false;
            state.removal_ms = 0;
            state.listing_ms = 0;
        });
        self.center.release();
    }

    /// The time of a scheduled one comes, if there is any.
    fn come_due(&self, choice: u32) {
        let count = self.center.read(|state| state.scheduled.len());
        if count > 0 {
            self.center.come_due(choice as usize % count);
        }
    }
}

fn known(notices: &[FakeNotice]) -> Vec<(NotificationId, String)> {
    let known = notices.iter().map(|notice| {
        let id = notice.identifier().rsplit('.').next();
        let id = id.and_then(|id| id.parse().ok()).expect("the half's name");
        (NotificationId::new(id), notice.title().to_owned())
    });
    known.collect()
}

impl TestSystem for Device {
    type Surface = AppleSurface;

    fn surface(self: &Arc<Self>, taps: TapSink) -> AppleSurface {
        if self.runs.fetch_add(1, Ordering::Relaxed) > 0 {
            self.center.restart();
        }
        self.center.read(|state| {
            state.gives_background_time = true;
            state.lands_in_any_order = self.kind != Kind::Prompt;
            state.passes_time_in_pauses = self.kind == Kind::ComesDue;
        });
        surface(&self.center, WAIT, taps)
    }

    /// Asked once all is over: the system takes the app's time back, and no task is left.
    fn on_screen(&self) -> Vec<(NotificationId, String)> {
        assert_eq!(self.center.expire_background_time(), 0);
        self.center.read(|state| known(&state.list))
    }

    fn scheduled(&self) -> Vec<(NotificationId, String)> {
        self.center.read(|state| known(&state.scheduled))
    }

    fn disturb(&self, choice: u32) {
        let (fault, detail) = (choice % 13, choice / 13);
        self.settle();
        let is_late = self.kind != Kind::Prompt;
        self.center.read(|state| match fault {
            0 => state.is_in_front = !state.is_in_front,
            1 => state.status = isize::from(detail % 2 == 0),
            2 => {
                state.post_answer = if detail % 2 == 0 {
                    PostAnswer::Failed
                } else {
                    PostAnswer::NotAllowed
                };
            }
            3 | 4 => {
                state.holds = Some(Asked::Post);
                state.takes_posts_late = detail % 3 != 0;
            }
            5 => state.holds = Some(Asked::Status),
            6 => state.holds = Some(Asked::List),
            7 => state.holds = Some(Asked::ListScheduled),
            8 => state.holds = Some(Asked::Delegate),
            9 => state.removals_ignored = usize::MAX,
            10 => state.removals_ignored = 1 + detail as usize % 3,
            12 => state.removal_ms = 1 + detail % 1_100,
            _ => {}
        });
        if is_late {
            self.center.read(|state| {
                state.delivery_ms = 1 + detail % 900;
                // Of one that is not listed nobody can tell that its removal was ignored.
                let ignores_removals = state.removals_ignored > 0;
                state.listing_ms = if ignores_removals { 0 } else { detail % 2_000 };
            });
        }
        if fault == 11 || self.kind == Kind::ComesDue && detail % 3 != 0 {
            self.come_due(detail);
        }
    }

    fn pass_time(&self, millis: u32) {
        self.center.pass_time(millis);
        assert!(self.center.read(|state| state.tasks_held) <= 1);
    }

    fn recover(&self) {
        self.settle();
        self.center.deliver_all();
    }
}

/// For a longer look: `FRAMEBIND_NOTICE_ORDERS=2000`.
fn orders() -> u32 {
    let asked = std::env::var("FRAMEBIND_NOTICE_ORDERS").ok();
    asked.and_then(|asked| asked.parse().ok()).unwrap_or(150)
}

#[test]
fn no_order_leaves_a_removed_one_for_certain() {
    check_random_orders(|| Device::new(Kind::Prompt), orders());
}

#[test]
fn no_order_leaves_a_removed_one_that_is_late() {
    check_random_orders(|| Device::new(Kind::Late), orders());
}

#[test]
fn no_order_leaves_a_removed_one_that_comes_due() {
    check_random_orders(|| Device::new(Kind::ComesDue), orders());
}
