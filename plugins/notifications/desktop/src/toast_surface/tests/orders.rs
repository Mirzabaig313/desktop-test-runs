//! Random orders of an app's calls over three kinds of Windows, each of which refuses, hangs, turns
//! notifications off and ignores removals.

use std::sync::Arc;

use framebind_plugin_notifications::platform::testing::{TestSystem, check_random_orders};

use super::fake::State;
use super::*;

const ORDERS: u32 = 700;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// It is there as the call returns.
    Prompt,
    /// It is up to 900 ms on its way, in neither list, and a removal takes up to 900 ms too. The
    /// scheduler takes 900 ms.
    Late,
    /// The same, and the time of a scheduled one comes often. It arrives by itself, 900 ms later,
    /// also behind a newer show.
    ComesDue,
}

struct Machine {
    kind: Kind,
    windows: FakeWindows,
}

fn known(notices: impl Iterator<Item = Notice>) -> Vec<(NotificationId, String)> {
    notices
        .map(|notice| (NotificationId::new(notice.id), notice.title))
        .collect()
}

/// Windows works as at the start. What is on its way stays there.
fn settle(state: &mut State) {
    state.is_on = true;
    state.refused = None;
    state.hangs = None;
    state.removals_ignored = 0;
}

impl TestSystem for Machine {
    type Surface = ToastSurface<FakeWindows>;

    fn surface(self: &Arc<Self>, taps: TapSink) -> Self::Surface {
        self.windows.with(State::begin_run);
        ToastSurface::new(self.windows.clone(), taps)
    }

    fn on_screen(&self) -> Vec<(NotificationId, String)> {
        known(self.windows.with(|state| state.center.clone()).into_iter())
    }

    fn scheduled(&self) -> Vec<(NotificationId, String)> {
        let schedule = self.windows.with(|state| state.schedule.clone());
        known(schedule.into_iter().map(|(notice, _)| notice))
    }

    fn disturb(&self, choice: u32) {
        const CALLS: [Call; 7] = [
            Call::IsOn,
            Call::Show,
            Call::Schedule,
            Call::Remove,
            Call::RemoveEvery,
            Call::Shown,
            Call::Unschedule,
        ];
        let (fault, detail) = (choice % 6, choice / 6);
        let call = CALLS[detail as usize % CALLS.len()];
        self.windows.with(|state| {
            settle(state);
            match fault {
                0 => state.is_on = false,
                1 => state.refused = Some(call),
                2 => state.hangs = Some(call),
                3 => state.removals_ignored = 1 + detail % 3,
                4 => state.removals_ignored = u32::MAX,
                _ => {}
            }
            if self.kind != Kind::Prompt {
                state.landing_ms = 1 + detail % 900;
                // The longest, so that a show lands sooner and would be covered.
                state.arrival_ms = Some(900);
                state.removal_ms = detail % 900;
            }
            let count = state.schedule.len();
            let is_due = fault == 5 || self.kind == Kind::ComesDue && detail % 3 != 0;
            if is_due && count > 0 {
                state.come_due(detail as usize % count);
            }
        });
    }

    fn pass_time(&self, millis: u32) {
        self.windows.with(|state| state.pass(millis));
    }

    fn is_hanging(&self) -> Option<bool> {
        // What `settle` let go of returns now.
        Some(
            self.windows
                .with(|state| state.hangs.is_some() && state.held > 0),
        )
    }

    fn recover(&self) {
        self.windows.with(|state| {
            settle(state);
            state.land_all();
            state.landing_ms = 0;
            state.arrival_ms = None;
            state.removal_ms = 0;
        });
    }
}

fn check(kind: Kind) {
    let make_machine = || {
        let windows = FakeWindows::new();
        Arc::new(Machine { kind, windows })
    };
    check_random_orders(make_machine, ORDERS);
}

#[test]
fn no_order_leaves_a_removed_toast() {
    check(Kind::Prompt);
}

#[test]
fn no_order_leaves_a_removed_late_toast() {
    check(Kind::Late);
}

#[test]
fn no_order_leaves_a_removed_toast_that_comes_due() {
    check(Kind::ComesDue);
}
