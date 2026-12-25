//! The Plugins page: the demo plugin (`framebind-plugin-demo`, channel `framebind.demo`) driven from widgets,
//! in `live_update`, the Live Updates plugin (channel `framebind.live_update`), in `https`,
//! the HTTPS plugin's card (channel `framebind.https`), which sends one `GET` to the measure
//! server and shows the status, or the refused line in a build that does not allow its host,
//! and in `platform`, the Platform cards after them: the host actions, the host and `Env`
//! values, the demo plugin's permission, the connectivity plugin and the file picker plugin.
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
use framebind_core::{
    BuildCx, ElementId, LiveRegion, Role, Semantics, Signal, View, on_cleanup, signal,
};
use framebind_widgets::{
    ButtonVariant, SPACE, TypeRole, button, card, column, row, scroll_view, text,
};

use crate::{Gallery, card_header, top_bar};

pub(crate) mod https;
pub(crate) mod live_update;
pub(crate) mod platform;

/// The plugins the Plugins page counts: the demo plugin and the Live Updates plugin. The HTTPS
/// card is not counted: its request reaches a server only in a measure build. Nor are the
/// connectivity and file picker plugins of the Platform cards: the count names the page's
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
        ))
        .gap(SPACE.m)
        .padding(SPACE.l),))
        .under_bars(),
    ))
    .grow(1.0)
}

/// Device info and Fail, each with its result line.
fn calls_card() -> impl View {
    let info = signal("not asked yet".to_owned());
    let failed = signal("not tried yet".to_owned());
    let (info_call, fail_call) = (Pending::default(), Pending::default());
    let ask_info = move || {
        cancel(&info_call);
        let handle = framebind_plugin_demo::device_info(move |r| {
            info.set(match r {
                Ok(d) => format!("{} · {} · {}", d.model, d.os_version, d.app_version),
                Err(e) => format!("{e:?}"),
            });
        });
        *info_call.borrow_mut() = Some(handle);
    };
    let ask_fail = move || {
        cancel(&fail_call);
        let handle = framebind_plugin_demo::fail(move |r| {
            failed.set(match r {
                Ok(()) => "ok".to_owned(),
                Err(e) => format!("{e:?}"),
            });
        });
        *fail_call.borrow_mut() = Some(handle);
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
        result_line("Device info", LiveRegion::Polite, move || info.get()),
        result_line("Fail", LiveRegion::Polite, move || failed.get()),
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
            cancel(&pending);
            line.set(WAITING.to_owned());
            let done = Rc::clone(&pending);
            let handle = framebind_plugin_demo::slow(SLOW_MILLIS, move |r| {
                done.borrow_mut().take();
                line.set(match r {
                    Ok(()) => "done".to_owned(),
                    Err(e) => format!("{e:?}"),
                });
            });
            *pending.borrow_mut() = Some(handle);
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
        result_line("Slow", LiveRegion::Polite, move || line.get()),
    ))
    .gap(SPACE.s)
}

/// The tick events' count.
fn ticks_card(ticks: Signal<u64>) -> impl View {
    card((
        card_header("Events", "one a second while shown"),
        result_line("Ticks", LiveRegion::Off, move || {
            format!("Ticks: {}", ticks.get())
        }),
    ))
    .gap(SPACE.s)
}

/// A result line in Body type. To accessibility services it is a label named `name` whose
/// value is the line, announced when it changes as `live` says: `LiveRegion::Polite` for a result,
/// `LiveRegion::Off` for a line that changes on its own every second, which would be read out
/// without end.
fn result_line(
    name: &'static str,
    live: LiveRegion,
    content: impl Fn() -> String + 'static,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let content = Rc::new(content);
        let read = Rc::clone(&content);
        let e = cx.element();
        let line = text(move || read()).style(TypeRole::Body).build(cx);
        cx.set_children(e, &[line]);
        cx.bind_semantics(e, move || Semantics {
            role: Role::Label,
            label: Some(name.to_owned()),
            value: Some(content()),
            live,
            ..Semantics::default()
        });
        // The box reads it; the text in it is not read a second time.
        cx.bind_semantics(line, || Semantics {
            hidden: true,
            ..Semantics::default()
        });
        e
    }
}
