//! The driver's test fixture: a window that writes what it saw when it drops, the gallery or
//! another app in a driver over the fake backend, an app of pictures ([`pictures`]), and the input
//! of a shell with no input (`TestInput`, in this crate's tests).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use crate::AppConfig;
#[cfg(test)]
use crate::host::HostCore;
use crate::host::Log;
use crate::plugin_native::QueueNative;
use crate::surface::SurfaceWindow;
use crate::testing::{FakeBackend, Probe, WAIT, lines, recording_log};
use crate::vsync_arm::NextWake;
use framebind_core::{
    BuildCx, Dimension, FieldKeyRules, FlingCurve, Image, ImageFit, ImageState, LayoutStyle,
};
use framebind_render::backend::{RenderBackend, RenderError};
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;
use framebind_text::FontCollection;

#[cfg(test)]
use super::drop_requests;
use super::{Configure, Driver, ShellInput, start_core};

/// One frame of a 60 Hz display, in ns: the step the tests' clock takes from frame to frame.
pub const FRAME_NS: i64 = 16_666_667;
/// The most frames a test draws to bring the gallery to rest.
const MAX_SETTLE_FRAMES: u32 = 200;
/// The most wakes a test waits for until its pictures are shown or refused: each picture sends a
/// few.
const MAX_PICTURE_WAKES: usize = 64;
/// The field keys of the fixture's driver: the clipboard keys and Alt shortcuts, as both desktop
/// shells give.
pub const FIELD_KEYS: FieldKeyRules = FieldKeyRules::new()
    .with_clipboard_keys(true)
    .with_alt_shortcuts(true);
/// The shell's window as the tests see it: when it drops, it writes one line to the log saying
/// whether the backend and the plugin queue were gone first.
pub struct TestWindow {
    pub(crate) id: u32,
    pub(crate) backend_dropped: Arc<AtomicBool>,
    pub(crate) queue: Arc<QueueNative>,
    pub(crate) log: Log,
}

impl TestWindow {
    /// The window `id`, which reads `backend_dropped` and `queue` when it drops and writes its
    /// line to `log`.
    pub fn new(
        id: u32,
        backend_dropped: Arc<AtomicBool>,
        queue: Arc<QueueNative>,
        log: Log,
    ) -> TestWindow {
        TestWindow {
            id,
            backend_dropped,
            queue,
            log,
        }
    }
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

/// A shown window's configure of `width` by `height`, unscaled.
pub(crate) fn sized(width: i32, height: i32) -> Configure {
    Configure {
        width,
        height,
        ..Configure::default()
    }
}

/// A configure that keeps the size and suspends the window, or shows it again.
pub fn suspended(suspended: bool) -> Configure {
    Configure {
        suspended,
        ..sized(0, 0)
    }
}

/// A driver of `config`'s app, its log, and the window the shell hands it at the first
/// configure.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "`window` and `probe` are read by this crate's tests only"
    )
)]
pub struct Fixture<I: ShellInput> {
    /// The driver, with the window attached and the app at rest.
    pub driver: Driver<TestWindow, I>,
    lines: Arc<Mutex<Vec<String>>>,
    pub(crate) window: Option<TestWindow>,
    pub(crate) probe: Option<Probe>,
}

/// A driver of `config`'s app over the fake backend with `fonts` and the shell's `input`, with
/// [`FIELD_KEYS`], its window attached by the first configure and the app brought to rest.
pub fn fixture_of<I: ShellInput>(fonts: FontCollection, config: AppConfig, input: I) -> Fixture<I> {
    fixture_with(fonts, config, FIELD_KEYS, input)
}

/// [`fixture_of`] with the field keys `field_keys`.
pub fn fixture_with<I: ShellInput>(
    fonts: FontCollection,
    config: AppConfig,
    field_keys: FieldKeyRules,
    input: I,
) -> Fixture<I> {
    let (lines, log) = recording_log();
    let log: Log = Arc::new(log);
    let core = start_core(fonts, &log, config).expect("the app builds");
    let (fake, probe) = FakeBackend::new();
    let window = TestWindow {
        id: 1,
        backend_dropped: Arc::clone(&probe.was_dropped),
        queue: core.plugin_native(),
        log: Arc::clone(&log),
    };
    let mut driver = Driver::new(core, FlingCurve::Host, field_keys, input, log);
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

/// A driver of an app that shows `images`, 64 dp each, with `adjust` applied to its config: at
/// rest, with the state each picture ended in.
pub fn pictures<I: ShellInput>(
    fonts: FontCollection,
    images: Vec<Image>,
    input: I,
    adjust: impl FnOnce(AppConfig) -> AppConfig,
) -> (Fixture<I>, Vec<ImageState>) {
    let made = Rc::new(RefCell::new(Vec::new()));
    let states = Rc::clone(&made);
    let config = AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let mut shown = Vec::new();
            for image in images {
                let picture = cx.image(image, ImageFit::Cover);
                cx.bind_layout(picture, || LayoutStyle {
                    width: Dimension::Dp(64.0),
                    height: Dimension::Dp(64.0),
                    ..LayoutStyle::default()
                });
                states.borrow_mut().push(cx.image_state(picture));
                shown.push(picture);
            }
            cx.set_children(root, &shown);
            root
        }
    });
    let mut fixture = fixture_of(fonts, adjust(config), input);
    let (woke, wakes) = mpsc::channel();
    let woke = Mutex::new(woke);
    fixture.driver.set_wake(Arc::new(move || {
        let _ = woke.lock().expect("no panic under the lock").send(());
    }));
    let memos = made.take();
    let mut now_ns = FRAME_NS * i64::from(MAX_SETTLE_FRAMES);
    for _ in 0..MAX_PICTURE_WAKES {
        let app = fixture.driver.core.app_mut();
        let states: Vec<_> =
            app.update(|| memos.iter().map(|state| state.get_untracked()).collect());
        if !states.contains(&ImageState::Loading) {
            return (fixture, states);
        }
        wakes.recv_timeout(WAIT).expect("a picture wakes the host");
        let next = fixture.driver.wake(now_ns);
        fixture.settle(next, now_ns);
        now_ns += FRAME_NS * i64::from(MAX_SETTLE_FRAMES);
    }
    panic!("a picture is neither shown nor refused");
}

impl<I: ShellInput> Fixture<I> {
    /// Answers each tick the driver asks for until it asks for none.
    pub fn settle(&mut self, mut next: NextWake, mut now_ns: i64) {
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
    pub fn configure(&mut self, asked: Configure, now_ns: i64) -> NextWake {
        self.driver
            .configure(asked, now_ns, &mut None, never)
            .expect("no backend is made")
    }

    /// How many frames the app handed to the renderer.
    pub fn submitted(&self) -> u64 {
        self.driver.core.submitted_frames()
    }

    /// The log's lines so far.
    pub fn lines(&self) -> Vec<String> {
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
#[cfg(test)]
pub(crate) struct TestInput;

#[cfg(test)]
thread_local! {
    /// Whether [`TestInput::end`] panics, as an app's own code can when its open input ends.
    pub(crate) static PANIC_AS_INPUT_ENDS: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

#[cfg(test)]
impl ShellInput for TestInput {
    fn end(&mut self, core: &mut HostCore) -> bool {
        assert!(!PANIC_AS_INPUT_ENDS.take(), "the app's own panic");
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
