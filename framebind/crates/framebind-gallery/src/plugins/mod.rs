//! The Plugins page: the demo plugin (`framebind-plugin-demo`, channel `framebind.demo`) driven from widgets,
//! in `live_update`, the Live Updates plugin (channel `framebind.live_update`), in `https`,
//! the HTTPS plugin's card (channel `framebind.https`), which sends one `GET` to the measure
//! server and shows the status, or the refused line in a build that does not allow its host,
//! and in `platform`, the Platform cards after them: the host actions, the host and `Env`
//! values, the demo plugin's permission, the connectivity plugin and the file picker plugin; then
//! the cards of `notifications`, `secure_store` and `app_settings`.
//! Device info and Fail show a reply or the error's `Debug` text; Slow waits five seconds on
//! the native side, and Cancel cancels it; the ticks line counts the plugin's events while the
//! page is shown.
//!
//! What the page starts belongs to the page's scope: the tick listener stops when the page is
//! popped (the native side stops ticking), a pending call is cancelled with it, and coming back
//! listens again from 0. A second tap on a button cancels that button's pending call first, so
//! taps do not pile calls up.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::plugin::{CallHandle, CancelToken};
use framebind_core::{LiveRegion, Signal, View, on_cleanup, signal, spawn};
use framebind_widgets::{ButtonVariant, SPACE, button, card, column, row, scroll_view, text};

use crate::{Gallery, card_header, top_bar};

pub(crate) mod app_settings;
pub(crate) mod https;
pub(crate) mod live_update;
pub(crate) mod notifications;
pub(crate) mod platform;
pub(crate) mod secure_store;

/// The plugins the Plugins page counts: the demo plugin and the Live Updates plugin. The HTTPS
/// card is not counted: its request reaches a server only in a measure build. Nor are the
/// connectivity, file picker, notifications and secure store plugins: the count names the page's
/// plugin demos, and the home screen's texts stay as they were.
const PLUGIN_NAMES: [&str; 2] = ["demo", "live update"];

/// How many plugins the home screen's subtitle and the Plugins row count.
pub(crate) const PLUGIN_COUNT: usize = PLUGIN_NAMES.len();

/// How long the Slow button asks the plugin to wait, in ms.
const SLOW_MILLIS: u32 = 5_000;

/// What the Slow line shows while the call is pending.
pub(crate) const WAITING: &str = "waiting…";

/// A button's pending call, if any: the next tap or Cancel cancels it.
type Pending = Rc<RefCell<Option<CallHandle>>>;

/// Cancels the call in `pending`, if any. Cancelling one that already replied does nothing.
fn cancel(pending: &Pending) -> bool {
    let handle = pending.borrow_mut().take();
    handle.map(CallHandle::cancel).is_some()
}

/// Cancels the call in `pending`, then makes the next one with `call` and keeps it there. The
/// borrow is not held while `call` runs: a reply may take the handle out.
fn restart(pending: &Pending, call: impl FnOnce() -> CallHandle) {
    cancel(pending);
    let handle = call();
    *pending.borrow_mut() = Some(handle);
}

/// The call in flight of one button: its token, which the next start and the end of the scope
/// cancel, and a count of starts, so the value of a call a newer one replaced is not shown.
struct Calls {
    token: RefCell<Option<CancelToken>>,
    started: Cell<u32>,
}

impl Calls {
    /// Calls whose token is cancelled when the current scope ends.
    fn scoped() -> Rc<Calls> {
        let calls = Rc::new(Calls {
            token: RefCell::new(None),
            started: Cell::new(0),
        });
        let ending = Rc::clone(&calls);
        on_cleanup(move || ending.cancel());
        calls
    }

    /// Cancels the call before, and gives the new call's token and number.
    fn start(&self) -> (CancelToken, u32) {
        self.cancel();
        let token = CancelToken::new();
        *self.token.borrow_mut() = Some(token.clone());
        let number = self.started.get().wrapping_add(1);
        self.started.set(number);
        (token, number)
    }

    /// Whether call `number` is the newest.
    fn is_newest(&self, number: u32) -> bool {
        self.started.get() == number
    }

    /// Starts a call, cancelling the one before, and runs `work` with its token on a pool thread
    /// ([`spawn`]); `done` gets the value on the UI thread only while the call is the newest, so
    /// a call a newer one replaced shows nothing. False when the call could not start.
    fn spawn_newest<T: Send + 'static>(
        self: &Rc<Self>,
        work: impl FnOnce(CancelToken) -> T + Send + 'static,
        done: impl FnOnce(T) + 'static,
    ) -> bool {
        let (token, number) = self.start();
        let calls = Rc::clone(self);
        spawn(
            move || work(token),
            move |value| {
                if calls.is_newest(number) {
                    done(value);
                }
            },
        )
    }

    fn cancel(&self) {
        let token = self.token.borrow_mut().take();
        if let Some(token) = token {
            token.cancel();
        }
    }
}

/// Runs in the screen's own scope, which the tick listener belongs to.
pub(crate) fn screen(g: Gallery) -> impl View {
    let ticks = signal(0_u64);
    framebind_plugin_demo::on_tick(move |seconds| ticks.set(seconds));
    column((
        top_bar(g, "Plugins"),
        scroll_view((column((
            calls_card(),
            slow_card(),
            ticks_card(ticks),
            https::https_card(crate::MEASURE_HOST),
            live_update::live_update_card(),
            platform::actions_card(),
            platform::values_card(g.lab.looks()),
            platform::permission_card(),
            platform::connectivity_card(),
            platform::file_card(),
            app_cards(g),
        ))
        .gap(SPACE.m)
        .padding(SPACE.l),))
        .under_bars(),
    ))
    .grow(1.0)
}

/// The cards of what an app adds first: notifications, the secure store and its settings. One view,
/// since a tuple of children ends at twelve.
fn app_cards(g: Gallery) -> impl View {
    column((
        notifications::notifications_card(g.last_tap),
        secure_store::secure_store_card(),
        app_settings::app_settings_card(g),
    ))
    .gap(SPACE.m)
}

/// Device info and Fail, each with its result line.
fn calls_card() -> impl View {
    let info = signal("not asked yet".to_owned());
    let failed = signal("not tried yet".to_owned());
    let (info_call, fail_call) = (Pending::default(), Pending::default());
    let ask_info = move || {
        restart(&info_call, || {
            framebind_plugin_demo::device_info(move |r| {
                info.set(match r {
                    Ok(d) => format!("{} · {} · {}", d.model, d.os_version, d.app_version),
                    Err(e) => format!("{e:?}"),
                });
            })
        });
    };
    let ask_fail = move || {
        restart(&fail_call, || {
            framebind_plugin_demo::fail(move |r| {
                failed.set(match r {
                    Ok(()) => "ok".to_owned(),
                    Err(e) => format!("{e:?}"),
                });
            })
        });
    };
    card((
        card_header("Calls", "one reply each"),
        row((
            button("Device info").on_tap(ask_info),
            button("Fail")
                .variant(ButtonVariant::Tonal)
                .on_tap(ask_fail),
        ))
        .gap(SPACE.s),
        text(move || info.get())
            .name("Device info")
            .live(LiveRegion::Polite),
        text(move || failed.get())
            .name("Fail")
            .live(LiveRegion::Polite),
    ))
    .gap(SPACE.s)
}

/// Slow (5 s) and its Cancel.
fn slow_card() -> impl View {
    let line = signal("not started".to_owned());
    let pending = Pending::default();
    let start = {
        let pending = Rc::clone(&pending);
        move || {
            let done = Rc::clone(&pending);
            restart(&pending, || {
                line.set(WAITING.to_owned());
                framebind_plugin_demo::slow(SLOW_MILLIS, move |r| {
                    done.borrow_mut().take();
                    line.set(match r {
                        Ok(()) => "done".to_owned(),
                        Err(e) => format!("{e:?}"),
                    });
                })
            });
        }
    };
    let stop = move || {
        if cancel(&pending) {
            line.set("cancelled".to_owned());
        }
    };
    card((
        card_header("Slow", "cancel reaches the plugin"),
        row((
            button("Slow (5 s)").on_tap(start),
            button("Cancel").variant(ButtonVariant::Tonal).on_tap(stop),
        ))
        .gap(SPACE.s),
        text(move || line.get())
            .name("Slow")
            .live(LiveRegion::Polite),
    ))
    .gap(SPACE.s)
}

/// The tick events' count.
fn ticks_card(ticks: Signal<u64>) -> impl View {
    card((
        card_header("Events", "one a second while shown"),
        // Not announced: a line that changes every second would be read out without end.
        text(move || format!("Ticks: {}", ticks.get())).name("Ticks"),
    ))
    .gap(SPACE.s)
}
