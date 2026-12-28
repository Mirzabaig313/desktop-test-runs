//! The frame loop's vsync callback on Android 13 (API 33) and later.
//!
//! The NDK's callback gets the frame's timelines, which Java's `Choreographer.postFrameCallback`
//! does not, so it can keep a wanted present time before it calls the activity's `doFrame`. While a
//! finger is down the frames are Java's, as those run after the input of their vsync, and
//! `nativeVsyncTimes` keeps their present time.
//!
//! A posted callback cannot be removed. Each post therefore holds a reference to the [`Vsync`],
//! which the callback takes back, and a cancelled callback arrives and does nothing. The callback
//! holds no host guard while it calls up, as `doFrame` calls into the host again.

use std::ffi::c_void;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use jni::EnvUnowned;
use jni::objects::{JClass, JObject};
use jni::sys::{JNI_FALSE, jboolean, jlong};
use ndk_sys::AChoreographerFrameCallbackData;

use self::symbols::{Symbols, symbols};
use self::target::Target;
use super::{app, guarded, to_jboolean};
use crate::vsync::{FrameRun, PostOutcome, VsyncSlot, desired_present_ns};

mod symbols;
mod target;

pub(super) struct Vsync {
    slot: Arc<VsyncSlot>,
    symbols: &'static Symbols,
    /// The activity, or `None` after [`Vsync::shut_down`]. No code runs under the lock that could
    /// leave it half changed, so a poisoned lock is recovered.
    target: Mutex<Option<Target>>,
}

impl Vsync {
    fn new(slot: Arc<VsyncSlot>, symbols: &'static Symbols, target: Target) -> Vsync {
        Vsync {
            slot,
            symbols,
            target: Mutex::new(Some(target)),
        }
    }

    fn lock_target(&self) -> MutexGuard<'_, Option<Target>> {
        self.target.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Posts the callback for the next vsync, unless one is waiting. False when the thread has no
    /// choreographer or the host was destroyed; the caller then posts through Java.
    pub(super) fn post(self: &Arc<Self>) -> bool {
        // SAFETY: a plain query, null on a thread with no looper, which is checked below.
        let choreographer = unsafe { (self.symbols.get_instance)() };
        if choreographer.is_null() {
            return false;
        }
        match self.slot.begin_post() {
            PostOutcome::Closed => false,
            PostOutcome::Pending => true,
            PostOutcome::Posted => {
                let data = Arc::into_raw(Arc::clone(self)).cast_mut().cast::<c_void>();
                // SAFETY: `choreographer` is the calling thread's and non-null. `data` comes from
                // `Arc::into_raw`, and the choreographer passes it once to `on_vsync`, which takes
                // it back.
                unsafe {
                    (self.symbols.post_vsync_callback)(choreographer, Some(on_vsync), data);
                }
                true
            }
        }
    }

    /// A callback already posted still arrives and does nothing.
    pub(super) fn cancel(&self) {
        self.slot.cancel();
    }

    /// Ends the callback for good and releases the activity.
    pub(super) fn shut_down(&self) {
        self.slot.close();
        let target = self.lock_target().take();
        if let Some(target) = target {
            // SAFETY: the target came from `Target::new` and is released once, as `take` left
            // `None`. The slot is closed, so no later callback calls it.
            unsafe { target.release() };
        }
    }

    /// Keeps the present time of the callback's frame and calls the activity's `doFrame`.
    ///
    /// # Safety
    /// `data` is the callback data of the callback running now.
    unsafe fn run(&self, data: *const AChoreographerFrameCallbackData) -> FrameRun {
        if !self.slot.arrive() {
            return FrameRun::Stale;
        }
        let Some(target) = *self.lock_target() else {
            return FrameRun::NotCalled;
        };
        let api = self.symbols;
        // SAFETY: `data` is valid for the whole call (caller), and each function has its signature
        // from the NDK's header.
        let (frame_time_ns, count, preferred) = unsafe {
            (
                (api.frame_time_nanos)(data),
                (api.timelines_length)(data),
                (api.preferred_timeline_index)(data),
            )
        };
        let desired = desired_present_ns(count, preferred, |index| {
            // SAFETY: as above; `desired_present_ns` asks only for indices below `count`.
            unsafe { (api.timeline_expected_time)(data, index) }
        });
        self.slot.keep(frame_time_ns, desired);
        // SAFETY: `target` is not released: `shut_down` closes the slot first and runs on this
        // thread too. This is the main thread, inside the choreographer's dispatch.
        if unsafe { target.call(frame_time_ns) } {
            FrameRun::Called
        } else {
            FrameRun::NotCalled
        }
    }
}

/// Never unwinds into the choreographer. If `doFrame` was not called, the callback is posted again:
/// the activity waits for that frame and would not post another.
unsafe extern "C" fn on_vsync(data: *const AChoreographerFrameCallbackData, arg: *mut c_void) {
    // SAFETY: `arg` is the pointer `Vsync::post` made with `Arc::into_raw`, one for each post, and
    // the choreographer calls this once for each.
    let vsync = unsafe { Arc::from_raw(arg.cast_const().cast::<Vsync>()) };
    let run = guarded("vsyncCallback", FrameRun::NotCalled, || {
        // SAFETY: `data` is this callback's own data, valid until it returns.
        unsafe { vsync.run(data) }
    });
    if run.needs_repost() {
        guarded("vsyncRepost", false, || vsync.post());
    }
}

/// Main thread. Starts the vsync callback for `activity`, the `HostActivity`. False below API 33,
/// with a function missing, and for a bad host or activity; the frames then stay on Java's
/// choreographer. True again for a host already started.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeVsyncStart<'caller>(
    env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
    activity: JObject<'caller>,
) -> jboolean {
    guarded("nativeVsyncStart", JNI_FALSE, || {
        let Some(mut held) = app(host) else {
            return JNI_FALSE;
        };
        let app = &mut *held;
        if app.vsync.is_some() {
            return to_jboolean(true);
        }
        let Some(symbols) = symbols() else {
            return JNI_FALSE;
        };
        if activity.is_null() {
            return JNI_FALSE;
        }
        // SAFETY: `env` is this call's with no exception pending, and `activity` is a live,
        // non-null reference.
        let Some(target) = (unsafe { Target::new(env.as_raw(), activity.as_raw()) }) else {
            return JNI_FALSE;
        };
        app.vsync = Some(Arc::new(Vsync::new(app.host.vsync_slot(), symbols, target)));
        to_jboolean(true)
    })
}

/// Main thread. Posts one vsync callback, which calls the activity's `doFrame`. False when the
/// caller has to post through Java.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePostVsync<'caller>(
    _env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
) -> jboolean {
    guarded("nativePostVsync", JNI_FALSE, || {
        // The post only queues, so the guard on the host is gone before the callback runs.
        let vsync = app(host).and_then(|held| held.vsync.clone());
        to_jboolean(vsync.is_some_and(|vsync| vsync.post()))
    })
}

/// Main thread. The posted callback no longer counts, as after `Choreographer.removeFrameCallback`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeCancelVsync<'caller>(
    _env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
) {
    guarded("nativeCancelVsync", (), || {
        if let Some(held) = app(host)
            && let Some(vsync) = &held.vsync
        {
            vsync.cancel();
        }
    });
}

/// Main thread. Keeps the present time of a frame that Java's choreographer runs, for the
/// `nativeFrame` that follows. `present_nanos` is that frame's expected present time and
/// `next_present_nanos` the next refresh's, or 0 for none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeVsyncTimes<'caller>(
    _env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
    frame_time_nanos: jlong,
    present_nanos: jlong,
    next_present_nanos: jlong,
) {
    guarded("nativeVsyncTimes", (), || {
        if let Some(held) = app(host) {
            let times = [present_nanos, next_present_nanos];
            let desired = desired_present_ns(times.len(), 0, |index| times[index]);
            held.host.vsync_slot().keep(frame_time_nanos, desired);
        }
    });
}
