//! The Plugins page: a card for each plugin and for each host service.
//!
//! Calls belong to the page's scope, so popping the page cancels them and stops its listeners. A
//! second tap on a button cancels its earlier call.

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

/// The plugins with a card on this page.
pub(crate) const PLUGIN_COUNT: usize = 7;

/// In ms.
const SLOW_MILLIS: u32 = 5_000;

pub(crate) const WAITING: &str = "waiting…";

/// A button's pending call.
type Pending = Rc<RefCell<Option<CallHandle>>>;

/// Cancels the pending call. False when there was none.
fn cancel(pending: &Pending) -> bool {
    let handle = pending.borrow_mut().take();
    handle.map(CallHandle::cancel).is_some()
}

/// Cancels the pending call and keeps the one that `call` makes. `pending` is not borrowed during
/// `call`, since a reply may take the handle out.
fn restart(pending: &Pending, call: impl FnOnce() -> CallHandle) {
    cancel(pending);
    let handle = call();
    *pending.borrow_mut() = Some(handle);
}

/// A button's calls on pool threads, of which only the newest may show its result.
struct Calls {
    token: RefCell<Option<CancelToken>>,
    started: Cell<u32>,
}

impl Calls {
    /// Cancels the call in flight when the current scope ends.
    fn scoped() -> Rc<Calls> {
        let calls = Rc::new(Calls {
            token: RefCell::new(None),
            started: Cell::new(0),
        });
        let ending = Rc::clone(&calls);
        on_cleanup(move || ending.cancel());
        calls
    }

    /// Cancels the call in flight, and returns the new call's token and number.
    fn start(&self) -> (CancelToken, u32) {
        self.cancel();
        let token = CancelToken::new();
        *self.token.borrow_mut() = Some(token.clone());
        let number = self.started.get().wrapping_add(1);
        self.started.set(number);
        (token, number)
    }

    fn is_newest(&self, number: u32) -> bool {
        self.started.get() == number
    }

    /// Cancels the call in flight and runs `work` on a pool thread. `done` gets the value on the UI
    /// thread, unless a newer call replaced this one. False when the call could not start.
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

/// The tick listener belongs to the screen's scope.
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

/// Grouped, since a tuple holds at most twelve children.
fn app_cards(g: Gallery) -> impl View {
    column((
        notifications::notifications_card(g.last_tap),
        secure_store::secure_store_card(),
        app_settings::app_settings_card(g),
    ))
    .gap(SPACE.m)
}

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

fn ticks_card(ticks: Signal<u64>) -> impl View {
    card((
        card_header("Events", "one a second while shown"),
        // Not a live region: a screen reader would announce it every second.
        text(move || format!("Ticks: {}", ticks.get())).name("Ticks"),
    ))
    .gap(SPACE.s)
}
