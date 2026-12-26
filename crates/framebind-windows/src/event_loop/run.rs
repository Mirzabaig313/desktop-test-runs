//! The loop itself: wait, tell the window what came, hand it its messages, until it closes.

use super::waits::Waits;
use crate::wake::WakeLatch;
use crate::window::win32::Window;
use crate::window::{LOOP_FAILED_EXIT_CODE, WindowEvent};

/// Runs `window` until it closes and returns the process's exit code. `latch` is the app's wake
/// hook over [`Waits::wake_signal`].
pub(crate) fn run_loop<S: Fn()>(window: &Window, waits: &Waits, latch: &WakeLatch<S>) -> i32 {
    while run_turn(window, waits, latch) {}
    window.exit_code().unwrap_or(LOOP_FAILED_EXIT_CODE)
}

/// One wait and what it brought; false once the window is closed. The wake and the deadline go to
/// the window as events of their own, each inside the guard, then the messages run.
pub(crate) fn run_turn<S: Fn()>(window: &Window, waits: &Waits, latch: &WakeLatch<S>) -> bool {
    let Some(ready) = waits.wait() else {
        window.fail();
        return false;
    };
    if ready.wake && latch.take() {
        window.deliver(WindowEvent::Wake);
    }
    if ready.timer {
        window.deliver(WindowEvent::Deadline);
    }
    if ready.low_memory {
        window.deliver(WindowEvent::LowMemory);
    }
    waits.run_messages();
    window.exit_code().is_none()
}
