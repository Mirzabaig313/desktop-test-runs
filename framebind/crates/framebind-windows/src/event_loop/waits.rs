//! The loop's handles, its wait and its clock, and the event the close waits on for the render
//! thread ([`ReleaseEvent`]).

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

/// Both the event and the timer reset when a wait takes them.
pub(crate) struct Waits {
    /// Shared with the wake hook, which can outlive the loop on another thread.
    wake: Arc<OwnedHandle>,
    timer: OwnedHandle,
    /// Saves a call to Windows for each frame that cancels a timer that is not set.
    timer_set: Cell<bool>,
    /// The low notification, then the high one. If Windows refuses one, an event that is never set
    /// takes its place.
    memory: [OwnedHandle; 2],
    watch: Cell<MemoryWatch>,
}

impl Waits {
    /// `None` when Windows gives no handle.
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
        // Both are owned before either is checked, so one is closed when the other failed.
        // SAFETY: each handle was made above and has no other owner.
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

    /// Wakes the loop, from any thread. If the loop is not waiting yet, its next wait ends at once.
    pub(crate) fn wake_signal(&self) -> impl Fn() + Send + Sync + 'static {
        let wake = Arc::clone(&self.wake);
        move || {
            // SAFETY: the closure holds the event open.
            let _ = unsafe { SetEvent(handle(&wake)) };
        }
    }

    /// False when Windows refuses. Cancelling also takes the signal of a timer that has already
    /// fired.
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
                // SAFETY: the timer is open and `due_100ns` outlives the call. No callback is
                // passed, and a period of 0 fires once.
                unsafe { SetWaitableTimer(timer, &due_100ns, 0, None, None, false) }.is_ok()
            }
        }
    }

    /// Waits for the next thing to do. Messages that came before the wait end it too. `None` when
    /// the wait failed.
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

    /// Runs the thread's messages until none is left. This calls window procedures, so the caller
    /// holds no borrow of a window's state.
    pub(crate) fn run_messages(&self) {
        let mut message = MSG::default();
        // SAFETY: `message` outlives each call. `DispatchMessageW` gets what Windows wrote into it.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    /// Whether the timer has fired. Takes its signal.
    fn take_timer(&self) -> bool {
        // SAFETY: the timer is open. A wait of 0 ms only looks.
        unsafe { WaitForSingleObject(handle(&self.timer), 0) == WAIT_OBJECT_0 }
    }
}

/// Falls back to an event that is never set when Windows refuses the notification. `None` when it
/// gives no handle at all.
fn memory_notification(
    kind: windows::Win32::System::Memory::MEMORY_RESOURCE_NOTIFICATION_TYPE,
) -> Option<OwnedHandle> {
    // SAFETY: the type is one of the two Windows defines.
    let made = unsafe { CreateMemoryResourceNotification(kind) }
        // SAFETY: no attributes and no name are allowed.
        .or_else(|_| unsafe { CreateEventW(None, true, false, None) });
    // SAFETY: made above, with no other owner. `CloseHandle`, which `OwnedHandle` calls, closes
    // both kinds.
    made.ok().map(|made| unsafe { owned(made) })
}

/// The frame clock in ns, from the performance counter. Pointer times use the same clock
/// ([`counter_ns`]).
pub(crate) fn now_ns() -> i64 {
    let mut count = 0;
    // SAFETY: `count` outlives the call, which never fails on a supported Windows.
    let _ = unsafe { QueryPerformanceCounter(&mut count) };
    counter_ns(u64::try_from(count).unwrap_or(0), counter_frequency())
}

/// Ticks per second of the performance counter, or 0 if Windows refuses.
pub(crate) fn counter_frequency() -> u64 {
    static FREQUENCY: OnceLock<u64> = OnceLock::new();
    *FREQUENCY.get_or_init(|| {
        let mut frequency = 0;
        // SAFETY: `frequency` outlives the call, which never fails on a supported Windows.
        let _ = unsafe { QueryPerformanceFrequency(&mut frequency) };
        u64::try_from(frequency).unwrap_or(0)
    })
}

/// Set by the thread that dropped a render backend, and waited for on the UI thread by the close.
/// An earlier backend may have left it set, so the caller checks its release after each wait.
pub(crate) struct ReleaseEvent {
    /// Shared with the signals, which can outlive the window on the render thread.
    event: Arc<OwnedHandle>,
}

impl ReleaseEvent {
    /// `None` when Windows gives no handle.
    pub(crate) fn new() -> Option<ReleaseEvent> {
        // SAFETY: no attributes and no name are allowed.
        let made = unsafe { CreateEventW(None, false, false, None) }.ok()?;
        // SAFETY: made above, with no other owner.
        let event = unsafe { owned(made) };
        Some(ReleaseEvent {
            event: Arc::new(event),
        })
    }

    /// Sets the event, from any thread.
    pub(crate) fn signal(&self) -> Box<dyn Fn() + Send + Sync> {
        let event = Arc::clone(&self.event);
        Box::new(move || {
            // SAFETY: the closure holds the event open.
            let _ = unsafe { SetEvent(handle(&event)) };
        })
    }

    /// Waits until the event is set. Messages that other threads send meanwhile are handled, since
    /// a graphics driver on the render thread may send the window one and wait for the answer.
    /// Posted messages stay in the queue. False when the wait failed.
    ///
    /// This calls window procedures, so the caller holds no borrow of a window's state.
    pub(crate) fn wait_sent(&self) -> bool {
        let handles = [handle(&self.event)];
        loop {
            // SAFETY: the event is open for the whole call.
            let answer = unsafe {
                MsgWaitForMultipleObjectsEx(
                    Some(&handles),
                    INFINITE,
                    QS_SENDMESSAGE,
                    // A message sent before the wait ends it too.
                    MWMO_INPUTAVAILABLE,
                )
            };
            match answer.0 {
                0 => return true,
                1 => {
                    let mut message = MSG::default();
                    // SAFETY: `message` outlives the call. With these flags the call runs the sent
                    // messages and takes nothing out of the queue.
                    let _ = unsafe {
                        PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE)
                    };
                }
                _ => return false,
            }
        }
    }
}

/// The process's kernel and user time, each in units of 100 ns.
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

/// Takes ownership of `handle`.
///
/// # Safety
/// `handle` is open, has no other owner, and is one that `CloseHandle` closes.
unsafe fn owned(handle: HANDLE) -> OwnedHandle {
    // SAFETY: the caller upholds the contract.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

fn handle(owner: &OwnedHandle) -> HANDLE {
    HANDLE(owner.as_raw_handle())
}
