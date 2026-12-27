//! No way a show or a schedule ends in a half written in Rust frees a block that still holds its
//! text. A binary of its own, since it installs its own allocator.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use framebind_core::plugin::{HalfCall, HalfReply, PlatformHalf, Writer};
use framebind_plugin_notifications::platform::{
    LatePost, MAX_SURFACE_CALL_MS, NoticeEngine, NoticeSurface, PostAnswer, PostedNotification,
    Removal, SCHEDULE, SHOW, SurfaceError, SystemAbilities, testing,
};
use framebind_plugin_notifications::{NotificationId, PermissionState};
use framebind_test::free_spy::{FreeSpy, watch, watch_every_thread};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

const MARKER: &str = "marker text";

/// What the surface does with a post.
#[derive(Clone, Copy, Debug)]
enum Does {
    Post,
    Refuse,
    Fail,
    Panic,
}

struct Surface {
    does: Does,
    /// Where a post says that it came, and what it waits for.
    gate: Option<Mutex<(Sender<()>, Receiver<()>)>>,
    /// A post got the text.
    saw_text: Arc<AtomicBool>,
}

impl Surface {
    fn post(&self, notification: &PostedNotification<'_>) -> Result<PostAnswer, SurfaceError> {
        let has_text = notification.text == Some(MARKER);
        self.saw_text.store(has_text, Ordering::SeqCst);
        if let Some(gate) = &self.gate {
            let gate = gate.lock().expect("no panic");
            let _ = gate.0.send(());
            let _ = gate.1.recv();
        }
        match self.does {
            Does::Post => Ok(PostAnswer::Taken),
            Does::Refuse => Ok(PostAnswer::NotificationsOff),
            Does::Fail => Err(SurfaceError::Failed),
            Does::Panic => panic!("the surface panics"),
        }
    }
}

impl NoticeSurface for Surface {
    fn abilities(&self) -> SystemAbilities {
        let mut abilities = SystemAbilities::none();
        abilities.schedules_while_closed = true;
        abilities
    }

    fn access(&self) -> Result<PermissionState, SurfaceError> {
        Ok(PermissionState::Granted)
    }

    fn show(
        &self,
        _: NotificationId,
        notification: &PostedNotification<'_>,
        _: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        self.post(notification)
    }

    fn schedule(
        &self,
        _: NotificationId,
        _: u32,
        notification: &PostedNotification<'_>,
        _: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        self.post(notification)
    }

    fn remove_shown(&self, _: &[NotificationId]) -> Result<Removal, SurfaceError> {
        Ok(Removal::Done)
    }

    fn remove_scheduled(&self, _: &[NotificationId]) -> Result<(), SurfaceError> {
        Ok(())
    }
}

/// A request with `marker` in every text, at the lock screen's mode `lock_screen`. An `id` past 23
/// breaks a rule.
fn request(marker: &str, method: u32, id: u32, lock_screen: u8) -> Vec<u8> {
    let mut w = Writer::sensitive();
    w.u8(1).u32(id);
    if method == SCHEDULE {
        w.u32(1);
    }
    w.str("sync").some().str(marker);
    w.u8(1).str(marker).some().str(marker);
    w.u32(0).u8(lock_screen);
    w.finish()
}

fn half_call(call: (u32, Vec<u8>), is_cancelled: bool) -> HalfCall {
    let cancelled = Arc::new(AtomicBool::new(is_cancelled));
    let reply = HalfReply::new(1, true, cancelled, Arc::new(|_, _| {}));
    HalfCall::new(1, call.0, true, call.1, reply)
}

/// Runs one call and drops the engine. How many blocks were freed holding the marker, and whether
/// the surface got the text.
fn freed_by(does: Does, call: (u32, Vec<u8>), is_cancelled: bool) -> (u32, bool) {
    let saw_text = Arc::new(AtomicBool::new(false));
    let surface = Surface {
        does,
        gate: None,
        saw_text: Arc::clone(&saw_text),
    };
    let engine = NoticeEngine::new(|_| surface);
    let call = half_call(call, is_cancelled);
    let ((), freed) = watch(MARKER, || {
        engine.call(call);
        drop(engine);
    });
    (freed, saw_text.load(Ordering::SeqCst))
}

#[test]
fn a_posted_text_is_wiped_on_every_way_out() {
    for method in [SHOW, SCHEDULE] {
        for does in [Does::Post, Does::Refuse, Does::Fail, Does::Panic] {
            let freed = freed_by(does, (method, request(MARKER, method, 1, 2)), false);
            assert_eq!(freed, (0, true), "method {method}, {does:?}");
        }
    }
}

#[test]
fn a_text_that_is_dropped_is_wiped() {
    let whole = |method, id, lock_screen| (method, request(MARKER, method, id, lock_screen));
    for method in [SHOW, SCHEDULE] {
        let hidden = freed_by(Does::Post, whole(method, 1, 0), false);
        assert_eq!(hidden, (0, false), "a locked screen could show it");
        let cancelled = freed_by(Does::Post, whole(method, 1, 2), true);
        assert_eq!(cancelled, (0, false), "cancelled before its post");
        let refused = freed_by(Does::Post, whole(method, 24, 2), false);
        assert_eq!(refused, (0, false), "against a rule");
        let mut cut = whole(method, 1, 2);
        cut.1.pop();
        let cut = freed_by(Does::Post, cut, false);
        assert_eq!(cut, (0, false), "a message cut short");
    }
}

/// The surface's thread has the last share of the text then.
#[test]
fn the_text_of_a_hung_call_is_wiped() {
    const HUNG_MARKER: &str = "hung marker text";
    let (came_to, came) = mpsc::channel();
    let (go, go_from) = mpsc::channel();
    let engine = testing::engine_with_held_clock(|_| Surface {
        does: Does::Post,
        gate: Some(Mutex::new((came_to, go_from))),
        saw_text: Arc::default(),
    });
    let ((), freed) = watch_every_thread(HUNG_MARKER, || {
        let call = half_call((SHOW, request(HUNG_MARKER, SHOW, 1, 2)), false);
        std::thread::scope(|scope| {
            let running = scope.spawn(|| engine.call(call));
            came.recv().expect("the show runs");
            testing::pass_time(&engine, MAX_SURFACE_CALL_MS);
            running.join().expect("the call was given up on");
        });
        go.send(()).expect("the show waits");
        testing::run_until_idle(&engine, 500, || {});
    });
    assert_eq!(freed, 0);
}
