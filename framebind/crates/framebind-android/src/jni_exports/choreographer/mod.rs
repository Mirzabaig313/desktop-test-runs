//! The frame loop's vsync callback on Android 13 and later (API 33), posted from Rust.
//!
//! `HostActivity` posts the frame callback through `nativePostVsync` instead of Java's
//! `Choreographer.postFrameCallback` when this host started it (`nativeVsyncStart`). The NDK's
//! callback receives the frame's timelines, so it can keep the wanted present time of the frame
//! (`crate::vsync::desired_present_ns`) before it calls the activity's `doFrame`, which runs the
//! frame work as the Java callback does; `nativeFrame` then hands the kept time to the frame.
//! While a finger is down the frames are Java's, after the input of their vsync, and
//! `nativeVsyncTimes` keeps their present time in the same slot (D-PERF-11).
//!
//! A posted callback cannot be removed, so each post holds one reference to the [`Vsync`] (the
//! `data` pointer, from `Arc::into_raw`: no allocation per frame), and the callback always takes
//! it back with `Arc::from_raw`. A cancel and the host's destroy make a callback that has not
//! run stale ([`crate::vsync::VsyncSlot`]); a stale callback does nothing else. The callback holds
//! no host guard (`app`) while it calls up, so the frame's own calls into the host (`nativeFrame`
//! and the rest) find the host free.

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

/// One host's vsync callback: its slot, the NDK functions and the activity it calls.
pub(super) struct Vsync {
    slot: Arc<VsyncSlot>,
    symbols: &'static Symbols,
    /// The activity; `None` once [`Vsync::shut_down`] released it. The lock holds a `Copy` value
    /// and runs no other code, so a poisoned lock is recovered (`lock_target`).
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

    /// Posts the callback for the next vsync. True when one is posted or already waiting; false
    /// when no callback can be posted (the thread has no choreographer, or the host was
    /// destroyed), and the caller falls back to Java's.
    pub(super) fn post(self: &Arc<Self>) -> bool {
        // SAFETY: plain query of the calling thread's choreographer: null on a thread with no
        // looper, which is checked below.
        let choreographer = unsafe { (self.symbols.get_instance)() };
        if choreographer.is_null() {
            return false;
        }
        match self.slot.begin_post() {
            PostOutcome::Closed => false,
            PostOutcome::Pending => true,
            PostOutcome::Posted => {
                let data = Arc::into_raw(Arc::clone(self)).cast_mut().cast::<c_void>();
                // SAFETY: `choreographer` is the calling thread's, non-null. `data` is a
                // reference from `Arc::into_raw`; the choreographer calls `on_vsync` once with
                // it, and `on_vsync` takes it back with `Arc::from_raw`, its one use.
                unsafe {
                    (self.symbols.post_vsync_callback)(choreographer, Some(on_vsync), data);
                }
                true
            }
        }
    }

    /// The posted callback, if any, no longer counts: it still arrives and does nothing.
    pub(super) fn cancel(&self) {
        self.slot.cancel();
    }

    /// Ends the callback for good (the host is destroyed): a callback still posted does
    /// nothing, and the reference to the activity is released.
    pub(super) fn shut_down(&self) {
        self.slot.close();
        let target = self.lock_target().take();
        if let Some(target) = target {
            // SAFETY: the target was made by `Target::new`, is released here once (`take` left
            // `None`), and `run` can no longer call it: the slot is closed and no callback is
            // current. A release off a thread with no `JNIEnv` keeps the reference.
            unsafe { target.release() };
        }
    }

    /// A posted callback arrived with `data`: if it is the current one, keeps the present time
    /// of its frame and calls the activity's `doFrame` with the frame's time. Says whether the
    /// call was made, so the caller can post again when a current callback made none.
    ///
    /// # Safety
    /// `data` is the callback data the choreographer passed to the callback running now, valid
    /// until it returns.
    unsafe fn run(&self, data: *const AChoreographerFrameCallbackData) -> FrameRun {
        if !self.slot.arrive() {
            return FrameRun::Stale;
        }
        let Some(target) = *self.lock_target() else {
            return FrameRun::NotCalled;
        };
        let api = self.symbols;
        // SAFETY: `data` is valid for the whole call (caller), and each function has the
        // signature `symbols` checked by name and declared by type.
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
        // SAFETY: `target` is not released: `shut_down` takes it under the same lock and
        // closes the slot first, and this callback was current. The thread is the main
        // thread, inside the choreographer's dispatch.
        if unsafe { target.call(frame_time_ns) } {
            FrameRun::Called
        } else {
            FrameRun::NotCalled
        }
    }
}

/// The choreographer's vsync callback. Never unwinds into the choreographer ([`guarded`]). A
/// current callback that did not call the activity, or whose work panicked before the call, posts
/// the callback again: the activity keeps waiting for a frame until `doFrame` runs, and no other
/// post would come.
unsafe extern "C" fn on_vsync(data: *const AChoreographerFrameCallbackData, arg: *mut c_void) {
    // SAFETY: `arg` is the pointer `Vsync::post` made with `Arc::into_raw`, one for each post;
    // the choreographer calls this once for each, and this is where it is taken back. It cannot
    // panic.
    let vsync = unsafe { Arc::from_raw(arg.cast_const().cast::<Vsync>()) };
    let run = guarded("vsyncCallback", FrameRun::NotCalled, || {
        // SAFETY: `data` is this callback's own data, valid until it returns.
        unsafe { vsync.run(data) }
    });
    if run.needs_repost() {
        guarded("vsyncRepost", false, || vsync.post());
    }
}

/// Main thread. Starts this host's vsync callback for `activity`, which must be the
/// `HostActivity` (it implements `Choreographer.FrameCallback`): finds the NDK functions it needs
/// and keeps a reference to the activity. True when the callback is ready, and `HostActivity` posts
/// its frames through [`Java_dev_framebind_host_RustBridge_nativePostVsync`]; false on API 30 to
/// 32, with any function missing, or for a bad host or activity, and the frames stay on Java's
/// choreographer. Calling it again for a started host does nothing and returns true.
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
        // SAFETY: `env` is this call's `JNIEnv` with no exception pending (an entry's start),
        // and `activity` a live, non-null reference for the call.
        let Some(target) = (unsafe { Target::new(env.as_raw(), activity.as_raw()) }) else {
            return JNI_FALSE;
        };
        app.vsync = Some(Arc::new(Vsync::new(app.host.vsync_slot(), symbols, target)));
        to_jboolean(true)
    })
}

/// Main thread. Posts one vsync callback for the next frame, in place of Java's
/// `Choreographer.postFrameCallback`; the callback calls the activity's `doFrame`. True when a
/// callback is posted or already waiting; false when the vsync callback was not started or
/// cannot post, and the caller posts through Java.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePostVsync<'caller>(
    _env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
) -> jboolean {
    guarded("nativePostVsync", JNI_FALSE, || {
        // The guard on the host is dropped before the post's callback can run: it only queues.
        let vsync = app(host).and_then(|held| held.vsync.clone());
        to_jboolean(vsync.is_some_and(|vsync| vsync.post()))
    })
}

/// Main thread. The vsync callback posted by [`Java_dev_framebind_host_RustBridge_nativePostVsync`]
/// no longer counts, as `Choreographer.removeFrameCallback` would make it: the callback still
/// arrives and does nothing. Nothing happens without a posted callback.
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

/// Main thread. Keeps the present time of the frame at `frame_time_nanos`, which Java's
/// choreographer runs (the frames while a finger is down), for the `nativeFrame` that follows.
/// `present_nanos` is the frame's expected present time and `next_present_nanos` the next
/// refresh's. The rule is that of this host's own callback ([`desired_present_ns`]), so times that
/// do not increase, or none for the next refresh (0), keep no time.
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
