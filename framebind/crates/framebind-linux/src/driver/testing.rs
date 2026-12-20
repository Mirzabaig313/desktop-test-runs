//! The driver's test fixture: a window that writes what it saw when it drops, the gallery or
//! another app in a driver over the fake backend, and the input of a shell with no input
//! ([`TestInput`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use framebind_core::FlingCurve;
use framebind_host::AppConfig;
use framebind_host::host::{HostCore, Log};
use framebind_host::plugin_native::QueueNative;
use framebind_host::surface::SurfaceWindow;
use framebind_host::testing::{FakeBackend, Probe, lines, recording_log};
use framebind_host::vsync_arm::NextWake;
use framebind_render::backend::{RenderBackend, RenderError};
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;
use framebind_text::FontCollection;

use super::{Configure, Driver, ShellInput, drop_requests};

pub(crate) const FRAME_NS: i64 = 16_666_667;
/// The most frames a test draws to bring the gallery to rest.
const MAX_SETTLE_FRAMES: u32 = 200;
/// The shell's window as the tests see it: when it drops, it writes one line to the log saying
/// whether the backend and the plugin queue were gone first.
pub(crate) struct TestWindow {
    pub(crate) id: u32,
    pub(crate) backend_dropped: Arc<AtomicBool>,
    pub(crate) queue: Arc<QueueNative>,
    pub(crate) log: Log,
}

impl SurfaceWindow for TestWindow {
    fn same_window(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // A closed queue refuses the wake and `wait` returns `None`; an open one returns the
        // wake at once, so this never blocks.
        self.queue.wake();
        let queue_closed = self.queue.wait().is_none();
        let backend_dropped = self.backend_dropped.load(Ordering::SeqCst);
        (self.log)(&format!(
            "window_dropped backend_dropped={backend_dropped} queue_closed={queue_closed}"
        ));
    }
}

/// A shown window's configure of `width` by `height`.
pub(crate) fn sized(width: i32, height: i32) -> Configure {
    Configure {
        width,
        height,
        suspended: false,
    }
}

/// A configure that keeps the size and suspends the window, or shows it again.
pub(crate) fn suspended(suspended: bool) -> Configure {
    Configure {
        suspended,
        ..sized(0, 0)
    }
}

/// A driver of `config`'s app, its log, and the window the shell hands it at the first
/// configure.
pub(crate) struct Fixture<I: ShellInput> {
    pub(crate) driver: Driver<TestWindow, I>,
    lines: Arc<Mutex<Vec<String>>>,
    pub(crate) window: Option<TestWindow>,
    pub(crate) probe: Option<Probe>,
}

pub(crate) fn fixture_of<I: ShellInput>(fonts: FontCollection, config: AppConfig) -> Fixture<I> {
    let (lines, log) = recording_log();
    let log: Log = Arc::new(log);
    let core = HostCore::new(fonts, Arc::clone(&log), config);
    let (fake, probe) = FakeBackend::new();
    let window = TestWindow {
        id: 1,
        backend_dropped: Arc::clone(&probe.was_dropped),
        queue: core.plugin_native(),
        log: Arc::clone(&log),
    };
    let mut driver = Driver::new(core, FlingCurve::Host, log);
    let next = driver
        .configure(sized(0, 0), 0, &mut Some(window), move |_, _, _| {
            Ok::<_, RenderError>(Box::new(fake) as Box<dyn RenderBackend>)
        })
        .expect("the fake backend starts");
    let mut fixture = Fixture {
        driver,
        lines,
        window: None,
        probe: Some(probe),
    };
    fixture.settle(next, FRAME_NS);
    fixture
}

impl<I: ShellInput> Fixture<I> {
    /// Answers each tick the driver asks for until it asks for none.
    pub(crate) fn settle(&mut self, mut next: NextWake, mut now_ns: i64) {
        for _ in 0..MAX_SETTLE_FRAMES {
            if next != NextWake::Vsync {
                return;
            }
            next = self.driver.tick(now_ns);
            now_ns += FRAME_NS;
        }
        panic!("the app did not come to rest");
    }

    /// A configure of the attached window.
    pub(crate) fn configure(&mut self, asked: Configure, now_ns: i64) -> NextWake {
        self.driver
            .configure(asked, now_ns, &mut None, never)
            .expect("no backend is made")
    }

    pub(crate) fn submitted(&self) -> u64 {
        self.driver.core.submitted_frames()
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        lines(&self.lines)
    }
}

/// A backend factory a configure of a known size never calls.
pub(crate) fn never(
    _: &TestWindow,
    _: Size,
    _: &RendererConfig,
) -> Result<Box<dyn RenderBackend>, ()> {
    unreachable!("an attached driver makes no second backend")
}

/// The input of a shell with no input: nothing is ever open, and the app's platform requests are
/// let go.
#[derive(Default)]
pub(crate) struct TestInput;

impl ShellInput for TestInput {
    fn end(&mut self, core: &mut HostCore) -> bool {
        self.after_app_call(core)
    }

    fn after_app_call(&mut self, core: &mut HostCore) -> bool {
        drop_requests(core);
        false
    }

    fn is_repeating(&self) -> bool {
        false
    }
}
