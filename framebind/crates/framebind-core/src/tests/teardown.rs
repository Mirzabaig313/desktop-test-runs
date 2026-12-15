//! The order an `App`'s fields drop in: the runtime drops the clock, the plugin side and the
//! UI channel inbox, and the user closures they hold, while it is current. The app keeps a
//! clone of each, declared before the runtime so that it drops first.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use super::painter;
use crate::plugin::Channel;
use crate::{App, BuildCx, Signal, after, signal, ui_channel};

/// Held by a user closure. When it drops it reads a signal of its app, as a closure's `Drop`
/// may; the read panics when no runtime is current. `ran` records whether the read worked.
struct ReadsTheRuntimeOnDrop {
    probe: Signal<u8>,
    ran: Rc<Cell<Option<bool>>>,
}

impl Drop for ReadsTheRuntimeOnDrop {
    fn drop(&mut self) {
        let probe = self.probe;
        let read = catch_unwind(AssertUnwindSafe(|| probe.try_get()));
        self.ran.set(Some(read.is_ok()));
    }
}

const TEARDOWN: Channel = Channel::new("test.teardown");

#[test]
fn the_clock_the_plugin_side_and_the_inbox_drop_their_closures_while_the_runtime_is_current() {
    let timer = Rc::new(Cell::new(None));
    let listener = Rc::new(Cell::new(None));
    let receiver = Rc::new(Cell::new(None));
    let ran = (timer.clone(), listener.clone(), receiver.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let probe = signal(0u8);
            let guard = |ran: &Rc<Cell<Option<bool>>>| ReadsTheRuntimeOnDrop {
                probe,
                ran: ran.clone(),
            };
            let in_timer = guard(&ran.0);
            // Never due: the timer waits in the clock until the app drops.
            after(f32::INFINITY, move || drop(in_timer));
            let in_listener = guard(&ran.1);
            TEARDOWN.listen(move |_, _| {
                let _ = &in_listener;
            });
            let in_receiver = guard(&ran.2);
            let _sender = ui_channel(move |_: u8| {
                let _ = &in_receiver;
            });
            cx.element()
        }
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some());
    let states = || (timer.get(), listener.get(), receiver.get());
    assert_eq!(
        states(),
        (None, None, None),
        "each closure lives until the app drops"
    );

    drop(app);

    assert_eq!(timer.get(), Some(true), "the clock's timer");
    assert_eq!(listener.get(), Some(true), "the plugin side's listener");
    assert_eq!(receiver.get(), Some(true), "the inbox's receiver");
}
