//! The loop's handles on Windows: the wake event, the deadline timer, the wait over them and the
//! thread's messages, and the frame clock; the close's wait for the render thread
//! ([`ReleaseEvent`]); and the process's CPU time.

use std::cell::Cell;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{FILETIME, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Memory::{
    CreateMemoryResourceNotification, HighMemoryResourceNotification, LowMemoryResourceNotification,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CancelWaitableTimer, CreateEventW,
    CreateWaitableTimerExW, GetCurrentProcess, GetProcessTimes, INFINITE, SetEvent,
    SetWaitableTimer, TIMER_ALL_ACCESS, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_NOREMOVE,
    PM_QS_SENDMESSAGE, PM_REMOVE, PeekMessageW, QS_ALLINPUT, QS_SENDMESSAGE, TranslateMessage,
};

use super::{MemoryWatch, Ready, TimerSetting, Woken};
use crate::messages::pointer::counter_ns;

/// The wake event and the deadline timer. Both reset themselves when a wait takes them.
pub(crate) struct Waits {
    /// Shared with the wake hook, which can outlive the loop on a sender's thread.
    wake: Arc<OwnedHandle>,
    timer: OwnedHandle,
    /// Whether the timer was set since it was last cancelled or taken: a frame that wants another
    /// one cancels it every time, and most have no timer to cancel.
    timer_set: Cell<bool>,
    /// The low and the high memory notifications, in that order; an event never set in place of
    /// one Windows refused, so the wait's places stay the same and that one never fires.
    memory: [OwnedHandle; 2],
    watch: Cell<MemoryWatch>,
}

impl Waits {
    /// The two handles, unnamed and of this process alone, or `None` when Windows has none left.
    pub(crate) fn new() -> Option<Waits> {
        // SAFETY: no attributes and no name are allowed.
        let wake = unsafe { CreateEventW(None, false, false, None) };
        // SAFETY: as above.
        let timer = unsafe {
            CreateWaitableTimerExW(
                None,
                None,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        };
        // Both are owned before either is looked at, so one is closed when the other failed.
        // SAFETY: each was made by the call above and given to nobody else.
        let own =
            |made: windows::core::Result<HANDLE>| made.ok().map(|made| unsafe { owned(made) });
        let (wake, timer) = (own(wake), own(timer));
        let memory = [
            memory_notification(LowMemoryResourceNotification)?,
            memory_notification(HighMemoryResourceNotification)?,
        ];
        Some(Waits {
            wake: Arc::new(wake?),
            timer: timer?,
            timer_set: Cell::new(false),
            memory,
            watch: Cell::new(MemoryWatch::default()),
        })
    }

    /// The signal that wakes the loop, from any thread. It is the wake latch's: one `SetEvent`,
    /// which sends no message. A wait that has not begun finds the event set. The handle is open
    /// and an event, so the call does not fail.
    pub(crate) fn wake_signal(&self) -> impl Fn() + Send + Sync + 'static {
        let wake = Arc::clone(&self.wake);
        move || {
            // SAFETY: the closure holds the event open.
            let _ = unsafe { SetEvent(handle(&wake)) };
        }
    }

    /// Sets, cancels or keeps the timer; false when Windows refuses. A cancelled timer that has
    /// fired loses its signal too, so it ends no wait.
    pub(crate) fn set_timer(&self, setting: TimerSetting) -> bool {
        let timer = handle(&self.timer);
        match setting {
            TimerSetting::Keep => true,
            TimerSetting::Cancel if !self.timer_set.replace(false) => true,
            TimerSetting::Cancel => {
                // SAFETY: the timer is open.
                let cancelled = unsafe { CancelWaitableTimer(timer) }.is_ok();
                self.take_timer();
                cancelled
            }
            TimerSetting::Fire { due_100ns } => {
                self.timer_set.set(true);
                // SAFETY: the timer is open and `due_100ns` outlives the call. A period of 0 is
                // one shot, and no routine is called.
                unsafe { SetWaitableTimer(timer, &due_100ns, 0, None, None, false) }.is_ok()
            }
        }
    }

    /// Waits, with no timeout, until the event or the timer is set or the thread has a message,
    /// one that came before the wait too. `None` when the wait failed.
    pub(crate) fn wait(&self) -> Option<Ready> {
        let watch = self.watch.get();
        let memory = &self.memory[usize::from(watch == MemoryWatch::High)];
        // In the order of `WAKE_AT`, `TIMER_AT` and `MEMORY_AT`.
        let handles = [handle(&self.wake), handle(&self.timer), handle(memory)];
        // SAFETY: the handles are open for the whole call.
        let answer = unsafe {
            MsgWaitForMultipleObjectsEx(Some(&handles), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        let woken = Woken::of(answer.0);
        let mut ready = Ready::of(woken, || self.take_timer())?;
        if ready.timer {
            self.timer_set.set(false);
        }
        if woken == Woken::Memory {
            let (next, low) = watch.fired();
            self.watch.set(next);
            ready.low_memory = low;
        }
        Some(ready)
    }

    /// Hands every message of this thread's queue to its window, until none is left.
    ///
    /// **This runs window procedures.** Nothing of a window is borrowed when it is called.
    pub(crate) fn run_messages(&self) {
        let mut message = MSG::default();
        // SAFETY: `message` takes one message and outlives each call. `DispatchMessageW` calls the
        // procedure of the window the message names, with what Windows put in it.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    /// Whether the timer has fired, taking its signal.
    fn take_timer(&self) -> bool {
        // SAFETY: the timer is open; a wait of 0 ms only looks.
        unsafe { WaitForSingleObject(handle(&self.timer), 0) == WAIT_OBJECT_0 }
    }
}

/// The memory notification of `kind`, or an event never set when Windows refuses one: the wait
/// then never wakes for it. `None` when Windows has no handle left at all.
fn memory_notification(
    kind: windows::Win32::System::Memory::MEMORY_RESOURCE_NOTIFICATION_TYPE,
) -> Option<OwnedHandle> {
    // SAFETY: the type is one of the two Windows defines.
    let made = unsafe { CreateMemoryResourceNotification(kind) }
        // SAFETY: no attributes and no name; a manual-reset event that is never set.
        .or_else(|_| unsafe { CreateEventW(None, true, false, None) });
    // SAFETY: made by the call above and given to nobody else. The notification's handle is
    // closed with `CloseHandle`, as `OwnedHandle` does.
    made.ok().map(|made| unsafe { owned(made) })
}

/// The frame clock: `QueryPerformanceCounter` in ns, the clock of every time a client is given
/// and of a pointer's own times ([`counter_ns`]).
pub(crate) fn now_ns() -> i64 {
    let mut count = 0;
    // SAFETY: `count` takes one number. It does not fail on any Windows this host runs on.
    let _ = unsafe { QueryPerformanceCounter(&mut count) };
    counter_ns(u64::try_from(count).unwrap_or(0), counter_frequency())
}

/// The ticks a second of the performance counter, read once; 0, which gives the time 0, when
/// Windows refuses.
pub(crate) fn counter_frequency() -> u64 {
    static FREQUENCY: OnceLock<u64> = OnceLock::new();
    *FREQUENCY.get_or_init(|| {
        let mut frequency = 0;
        // SAFETY: `frequency` takes one number. It does not fail on any Windows this host runs on,
        // and a 0 would give the time 0.
        let _ = unsafe { QueryPerformanceFrequency(&mut frequency) };
        u64::try_from(frequency).unwrap_or(0)
    })
}

/// The event a backend's release sets, from the thread that dropped it, and the close's wait for
/// it on the UI thread. It resets itself when a wait takes it, so a set left by an earlier
/// backend ends one wait only; the caller looks at its release after each.
pub(crate) struct ReleaseEvent {
    /// Shared with the signals, which can outlive the window on the render thread.
    event: Arc<OwnedHandle>,
}

impl ReleaseEvent {
    /// An unnamed event of this process, not set, or `None` when Windows has none left.
    pub(crate) fn new() -> Option<ReleaseEvent> {
        // SAFETY: no attributes and no name; an auto-reset event that starts not set.
        let made = unsafe { CreateEventW(None, false, false, None) }.ok()?;
        // SAFETY: made by the call above and given to nobody else.
        let event = unsafe { owned(made) };
        Some(ReleaseEvent {
            event: Arc::new(event),
        })
    }

    /// The signal a release calls: one `SetEvent`, from any thread, which sends no message.
    pub(crate) fn signal(&self) -> Box<dyn Fn() + Send + Sync> {
        let event = Arc::clone(&self.event);
        Box::new(move || {
            // SAFETY: the closure holds the event open.
            let _ = unsafe { SetEvent(handle(&event)) };
        })
    }

    /// Waits until the event is set, and while it waits lets each message another thread sends
    /// this one run (`PeekMessageW` with `PM_QS_SENDMESSAGE`, which runs the sent messages and
    /// leaves the posted ones in the queue): a render thread whose graphics driver sends the
    /// window a message gets its answer. False when the wait failed.
    ///
    /// **This runs window procedures,** for sent messages only. Nothing of a window is borrowed
    /// when it is called: the closing client is out of its window's state.
    pub(crate) fn wait_sent(&self) -> bool {
        let handles = [handle(&self.event)];
        loop {
            // SAFETY: the event is open for the whole call.
            let answer = unsafe {
                MsgWaitForMultipleObjectsEx(
                    Some(&handles),
                    INFINITE,
                    QS_SENDMESSAGE,
                    // A sent message that came before the wait ends it too.
                    MWMO_INPUTAVAILABLE,
                )
            };
            match answer.0 {
                0 => return true,
                1 => {
                    let mut message = MSG::default();
                    // SAFETY: `message` takes one message and outlives the call; with
                    // `PM_NOREMOVE` and `PM_QS_SENDMESSAGE` the call runs the sent messages and
                    // takes nothing out of the queue.
                    let _ = unsafe {
                        PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE)
                    };
                }
                _ => return false,
            }
        }
    }
}

/// The process's kernel and user time so far, each in units of 100 ns, or `None` when Windows
/// does not answer.
pub(crate) fn process_times() -> Option<(u64, u64)> {
    let (mut created, mut exited) = (FILETIME::default(), FILETIME::default());
    let (mut kernel, mut user) = (FILETIME::default(), FILETIME::default());
    // SAFETY: the process's own pseudo handle, and four times that outlive the call.
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    }
    .ok()?;
    let units =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    Some((units(kernel), units(user)))
}

/// Takes over `handle`, which is closed on drop.
///
/// # Safety
/// `handle` is open, is owned by nothing else, and is one that `CloseHandle` closes.
unsafe fn owned(handle: HANDLE) -> OwnedHandle {
    // SAFETY: the caller's duty.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

/// The handle for a call, which the owner keeps open.
fn handle(owner: &OwnedHandle) -> HANDLE {
    HANDLE(owner.as_raw_handle())
}
