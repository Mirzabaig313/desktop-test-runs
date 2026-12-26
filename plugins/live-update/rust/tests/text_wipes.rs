//! No way a show ends frees a block that still holds its text. A binary of its own, since the
//! crate's unit tests install another allocator.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use framebind_core::plugin::{HalfCall, HalfReply, PlatformHalf, PluginError, Writer};
use framebind_plugin_live_update::platform::{
    LatePost, LiveSurface, LiveUpdateEngine, OnAccess, Outcome, PostedContent, Removal, SHOW,
    ShowReply,
};
use framebind_plugin_live_update::{Access, Promotion, PromotionAccess};
use framebind_test::free_spy::{FreeSpy, watch};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

const MARKER: &str = "marker text";

/// What happens while the surface posts.
#[derive(Clone, Copy, Debug, PartialEq)]
enum During {
    Nothing,
    Cancel,
    Close,
    Failure,
    GivesUp,
    Panic,
}

struct Surface {
    during: During,
    engine: Mutex<Weak<LiveUpdateEngine<Handle>>>,
    cancelled: Arc<AtomicBool>,
    /// A show got the text.
    saw_text: AtomicBool,
    late: Mutex<Option<LatePost>>,
}

/// The engine's share of the surface.
struct Handle(Arc<Surface>);

impl LiveSurface for Handle {
    fn access(&self) -> Result<Access, PluginError> {
        Ok(Access::new(true, PromotionAccess::Unsupported, 0))
    }

    fn request_notifications(&self, on_access: OnAccess) {
        on_access(self.access());
    }

    fn open_promotion_settings(&self) -> Result<bool, PluginError> {
        Ok(false)
    }

    fn keeps_off_lock_screen(&self) -> bool {
        true
    }

    fn show(
        &self,
        _: usize,
        _: bool,
        content: &PostedContent<'_>,
        late: LatePost,
    ) -> Result<ShowReply, PluginError> {
        let saw_text = content.text == Some(MARKER);
        self.0.saw_text.store(saw_text, Ordering::SeqCst);
        match self.0.during {
            During::Nothing => {}
            During::Cancel => self.0.cancelled.store(true, Ordering::SeqCst),
            During::Close => {
                self.0.cancelled.store(true, Ordering::SeqCst);
                let engine = self.0.engine.lock().expect("no panic").upgrade();
                engine.expect("the test keeps it").close();
            }
            During::Failure => return Err(PluginError::Missing),
            During::GivesUp => {
                *self.0.late.lock().expect("no panic") = Some(late);
                return Err(PluginError::Missing);
            }
            During::Panic => panic!("the surface panics"),
        }
        Ok(ShowReply {
            outcome: Outcome::Shown,
            promotion: Promotion::Unsupported,
        })
    }

    fn end(&self, _: usize) -> Result<Removal, PluginError> {
        Ok(Removal::Done)
    }

    fn end_all(&self) -> Result<Removal, PluginError> {
        Ok(Removal::Done)
    }
}

/// A show with the marker in every text. A `stale_after_ms` of 0 breaks a rule.
fn show(stale_after_ms: u32) -> Vec<u8> {
    let mut w = Writer::sensitive();
    w.u32(1).str(MARKER);
    w.some().str(MARKER);
    w.some().str(MARKER);
    w.u8(0).none();
    w.u8(1).some().str(MARKER);
    w.u32(stale_after_ms);
    w.finish()
}

/// Runs one show, and drops the engine. How many blocks were freed holding the marker, and
/// whether the surface got it.
fn freed_by(during: During, payload: Vec<u8>, is_cancelled: bool) -> (u32, bool) {
    let cancelled = Arc::new(AtomicBool::new(is_cancelled));
    let surface = Arc::new(Surface {
        during,
        engine: Mutex::new(Weak::new()),
        cancelled: Arc::clone(&cancelled),
        saw_text: AtomicBool::new(false),
        late: Mutex::new(None),
    });
    let engine = Arc::new(LiveUpdateEngine::new(Handle(Arc::clone(&surface))));
    *surface.engine.lock().expect("no panic") = Arc::downgrade(&engine);
    let reply = HalfReply::new(1, true, cancelled, Arc::new(|_, _| {}));
    let call = HalfCall::new(1, SHOW, true, payload, reply);
    let ((), freed) = watch(MARKER, || {
        let ran = catch_unwind(AssertUnwindSafe(|| engine.call(call)));
        assert_eq!(ran.is_err(), during == During::Panic);
        let late = surface.late.lock().expect("no panic").take();
        if let Some(late) = late {
            late.landed();
        }
        drop(engine);
    });
    (freed, surface.saw_text.load(Ordering::SeqCst))
}

#[test]
fn a_posted_text_is_wiped_on_every_way_out() {
    for during in [
        During::Nothing,
        During::Cancel,
        During::Close,
        During::Failure,
        During::GivesUp,
        During::Panic,
    ] {
        let freed = freed_by(during, show(120_000), false);
        assert_eq!(freed, (0, true), "{during:?}");
    }
}

#[test]
fn a_text_that_is_not_posted_is_wiped() {
    let cancelled = freed_by(During::Nothing, show(120_000), true);
    assert_eq!(cancelled, (0, false), "cancelled before its post");
    let refused = freed_by(During::Nothing, show(0), false);
    assert_eq!(refused, (0, false), "against a rule");
    let mut cut = show(120_000);
    cut.pop();
    let cut = freed_by(During::Nothing, cut, false);
    assert_eq!(cut, (0, false), "a message cut short");
}

#[test]
fn a_channel_name_is_wiped() {
    let surface = Arc::new(Surface {
        during: During::Nothing,
        engine: Mutex::new(Weak::new()),
        cancelled: Arc::default(),
        saw_text: AtomicBool::new(false),
        late: Mutex::new(None),
    });
    let engine = LiveUpdateEngine::new(Handle(surface));
    let mut w = Writer::sensitive();
    w.str(MARKER);
    let reply = HalfReply::new(1, true, Arc::default(), Arc::new(|_, _| {}));
    let name = framebind_plugin_live_update::platform::SET_CHANNEL_NAME;
    let call = HalfCall::new(1, name, true, w.finish(), reply);
    assert_eq!(watch(MARKER, || engine.call(call)).1, 0);
}
