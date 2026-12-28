use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use framebind_core::{BuildCx, UiSender, Visual, signal, ui_channel};
use framebind_render::backend::{FAILED_FRAME_FOUND_BY, RenderError};
use framebind_render::color::Rgba;
use framebind_render::renderer_config::{RendererConfig, RendererStage, StageChoice};
use framebind_text::FontCollection;

use super::*;
use crate::app_config::AppConfig;
use crate::host::{HostCore, NoAccessibility};
use crate::test_support::font;
use crate::testing::{Call, FakeBackend, Probe, WAIT, recording_log};

const SIZE: Size = Size { w: 1080, h: 2400 };

/// A window with an id; dropping it records the release and whether the backend made for
/// it was already gone.
struct FakeWindow {
    id: u32,
    events: Arc<Mutex<Vec<String>>>,
    backend_gone: Arc<Mutex<Option<Arc<AtomicBool>>>>,
}

impl SurfaceWindow for FakeWindow {
    fn same_window(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Drop for FakeWindow {
    fn drop(&mut self) {
        let gone = self
            .backend_gone
            .lock()
            .expect("lock")
            .as_ref()
            .map(|g| g.load(Ordering::SeqCst));
        self.events
            .lock()
            .expect("lock")
            .push(format!("release {} backend gone {gone:?}", self.id));
    }
}

struct Fixture {
    host: HostCore,
    slot: SurfaceSlot<FakeWindow>,
    events: Arc<Mutex<Vec<String>>>,
    probes: Vec<Probe>,
}

impl Fixture {
    fn new() -> Fixture {
        Fixture::with_app(AppConfig::new(framebind_gallery::gallery))
    }

    fn with_app(app: AppConfig) -> Fixture {
        Fixture::logging(app, Arc::new(recording_log().1))
    }

    fn logging(app: AppConfig, log: crate::host::Log) -> Fixture {
        let mut host = HostCore::new(FontCollection::single(font()), log, app);
        assert!(host.config(2.75, 1.0, 0, false, |_, _| {}));
        Fixture {
            host,
            slot: SurfaceSlot::default(),
            events: Arc::default(),
            probes: Vec::new(),
        }
    }

    /// A new reference to window `id`, as `ANativeWindow_fromSurface` hands one out.
    fn window(&self, id: u32) -> FakeWindow {
        self.events
            .lock()
            .expect("lock")
            .push(format!("acquire {id}"));
        FakeWindow {
            id,
            events: Arc::clone(&self.events),
            backend_gone: Arc::default(),
        }
    }

    fn events(&self) -> Vec<String> {
        std::mem::take(&mut *self.events.lock().expect("lock"))
    }
}

/// A backend maker that records the window it was made for, and keeps its probe.
fn maker<'a>(
    events: &'a Mutex<Vec<String>>,
    probes: &'a mut Vec<Probe>,
) -> impl FnOnce(&FakeWindow, Size, &RendererConfig) -> Result<Box<dyn RenderBackend>, RenderError> + 'a
{
    move |window, _size, _config| {
        let (fake, probe) = FakeBackend::new();
        *window.backend_gone.lock().expect("lock") = Some(Arc::clone(&probe.was_dropped));
        events
            .lock()
            .expect("lock")
            .push(format!("backend for {}", window.id));
        probes.push(probe);
        Ok(Box::new(fake))
    }
}

fn create(f: &mut Fixture, id: u32) {
    let window = f.window(id);
    f.slot
        .create(&mut f.host, window, SIZE, maker(&f.events, &mut f.probes))
        .expect("created");
}

fn change(f: &mut Fixture, id: u32, size: Size) -> Changed {
    let window = f.window(id);
    f.slot
        .change(&mut f.host, window, size, maker(&f.events, &mut f.probes))
        .expect("changed")
}

#[test]
fn the_same_window_only_resizes() {
    let mut f = Fixture::new();
    create(&mut f, 1);
    assert_eq!(f.events(), ["acquire 1", "backend for 1"]);
    let bigger = Size { w: 2400, h: 1080 };
    assert_eq!(change(&mut f, 1, bigger), Changed::Resized);
    // The second reference to the same window is given back at once; the backend stays.
    assert_eq!(f.events(), ["acquire 1", "release 1 backend gone None"]);
    assert!(!f.probes[0].was_dropped.load(Ordering::SeqCst));
    assert!(f.slot.is_attached());
    f.host.frame(0, &mut NoAccessibility);
    f.probes[0]
        .drawn
        .recv_timeout(crate::testing::WAIT)
        .expect("drawn");
    assert_eq!(*f.probes[0].resizes.lock().expect("lock"), [bigger]);
}

/// A window surface replaced while valid comes as `surfaceChanged` with another native
/// window: the old backend goes (on the render thread), then the old window, then a new
/// backend draws into the new window.
#[test]
fn another_window_reattaches() {
    let mut f = Fixture::new();
    create(&mut f, 1);
    f.events();
    assert_eq!(change(&mut f, 2, SIZE), Changed::Reattached);
    assert_eq!(
        f.events(),
        [
            "acquire 2",
            "release 1 backend gone Some(true)",
            "backend for 2"
        ]
    );
    assert_eq!(
        f.probes[0]
            .dropped
            .recv_timeout(crate::testing::WAIT)
            .expect("dropped"),
        "framebind-render",
        "the old backend is dropped on its render thread"
    );
    // The new backend draws the next frame.
    f.host.frame(0, &mut NoAccessibility);
    f.probes[1]
        .drawn
        .recv_timeout(crate::testing::WAIT)
        .expect("drawn on window 2");
    // Releasing drops the new backend before its window.
    f.slot.release(&mut f.host);
    assert_eq!(f.events(), ["release 2 backend gone Some(true)"]);
}

/// A change before any window (the window reported a size without `surfaceCreated`)
/// starts drawing, as a creation.
#[test]
fn a_change_without_a_window_attaches_one() {
    let mut f = Fixture::new();
    assert_eq!(change(&mut f, 7, SIZE), Changed::Reattached);
    assert_eq!(f.events(), ["acquire 7", "backend for 7"]);
    assert!(f.slot.is_attached());
}

#[test]
fn a_failed_backend_attaches_nothing_releases_window() {
    let mut f = Fixture::new();
    create(&mut f, 1);
    f.events();
    let window = f.window(2);
    let failed = f.slot.change(&mut f.host, window, SIZE, |_, _, _| {
        Err::<Box<dyn RenderBackend>, _>(RenderError::Unsupported("test"))
    });
    assert!(failed.is_err());
    assert_eq!(
        f.events(),
        [
            "acquire 2",
            "release 1 backend gone Some(true)",
            "release 2 backend gone None"
        ]
    );
    assert!(!f.slot.is_attached());
    assert_eq!(f.host.presented_frames(), u64::MAX, "nothing draws");
}

/// A null `Surface` reference never reaches `ANativeWindow_fromSurface`: no window, and
/// the lookup is not made.
#[test]
fn a_null_surface_gets_no_window_and_no_lookup() {
    let mut looked_up = false;
    let window = window_from_surface(true, || {
        looked_up = true;
        Some(7)
    });
    assert_eq!(window, None);
    assert!(!looked_up, "the lookup ran on a null surface");
}

/// A surface that is not null is looked up, and its window (or none) comes back.
#[test]
fn a_surface_is_looked_up() {
    assert_eq!(window_from_surface(false, || Some(7)), Some(7));
    assert_eq!(window_from_surface(false, || None::<u32>), None);
}

/// A maker that records the config it was handed and makes a fake backend.
fn config_recorder<'a>(
    seen: &'a Mutex<Vec<RendererConfig>>,
) -> impl FnOnce(&FakeWindow, Size, &RendererConfig) -> Result<Box<dyn RenderBackend>, RenderError> + 'a
{
    move |_window, _size, config| {
        seen.lock().expect("lock").push(*config);
        Ok(Box::new(FakeBackend::new().0))
    }
}

#[test]
fn the_config_reaches_the_backend_factory() {
    let wanted = RendererConfig::new()
        .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
        .with_frame_report(true);
    let mut f = Fixture::with_app(AppConfig::new(framebind_gallery::gallery).with_renderer(wanted));
    let seen = Mutex::new(Vec::new());
    let window = f.window(1);
    f.slot
        .create(&mut f.host, window, SIZE, config_recorder(&seen))
        .expect("created");
    // Another window is a new surface, which makes a new backend with the same config.
    let window = f.window(2);
    f.slot
        .change(&mut f.host, window, SIZE, config_recorder(&seen))
        .expect("changed");
    assert_eq!(*seen.lock().expect("lock"), [wanted, wanted]);
}

#[test]
fn an_app_without_renderer_passes_new_config() {
    let mut f = Fixture::new();
    let seen = Mutex::new(Vec::new());
    let window = f.window(1);
    f.slot
        .create(&mut f.host, window, SIZE, config_recorder(&seen))
        .expect("created");
    assert_eq!(*seen.lock().expect("lock"), [RendererConfig::new()]);
}

// --- Leaving the screen -------------------------------------------------------------------

/// The page of [`leaving_app`] once the app has left the screen.
const AWAY: Rgba = Rgba(20, 20, 20, 255);

/// The page of [`leaving_app`] while it is shown, for the last value sent to it.
fn shown(value: u8) -> Rgba {
    Rgba(value, 200, 200, 255)
}

/// The app of the leaving tests, made on a host that logs to `log`, and its sender.
struct Leaving {
    f: Fixture,
    sender: UiSender<u8>,
}

/// An app whose page is [`shown`] of the last value it got, 1 at the start, and [`AWAY`] once it
/// left the screen: its masked frame is told apart from what it showed.
fn leaving_app(sender: &Arc<Mutex<Option<UiSender<u8>>>>) -> AppConfig {
    let made = Arc::clone(sender);
    AppConfig::new(move || {
        let value = signal(1_u8);
        *made.lock().expect("lock") = Some(ui_channel(move |sent| value.set(sent)));
        move |cx: &mut BuildCx| {
            let foreground = cx.env().foreground;
            let root = cx.element();
            cx.bind_visual(root, move || {
                let page = if foreground.get() {
                    shown(value.get())
                } else {
                    AWAY
                };
                Visual::default().background(page)
            });
            root
        }
    })
}

/// A shown host of [`leaving_app`], changed by `config`, with no surface.
fn leaving(config: impl FnOnce(AppConfig) -> AppConfig, log: crate::host::Log) -> Leaving {
    let sender = Arc::default();
    let f = Fixture::logging(config(leaving_app(&sender)), log);
    let sender = sender.lock().expect("lock").take().expect("built");
    Leaving { f, sender }
}

/// An app as it is, and one that keeps its text in the background.
const BOTH: [fn(AppConfig) -> AppConfig; 2] = [|app| app, AppConfig::keep_text_in_background];

fn quiet() -> crate::host::Log {
    Arc::new(|_: &str| {})
}

/// Attaches `fake` to window 1 and draws a frame.
fn show(f: &mut Fixture, fake: FakeBackend, probe: &Probe) {
    let window = f.window(1);
    *window.backend_gone.lock().expect("lock") = Some(Arc::clone(&probe.was_dropped));
    f.slot
        .create(&mut f.host, window, SIZE, |_, _, _| {
            Ok::<_, RenderError>(Box::new(fake) as Box<dyn RenderBackend>)
        })
        .expect("created");
    f.host.frame(0, &mut NoAccessibility);
}

/// [`show`], with the frame drawn at the return: one that still waits is replaced by the next.
fn show_drawn(f: &mut Fixture, fake: FakeBackend, probe: &Probe) {
    show(f, fake, probe);
    probe.called.recv_timeout(WAIT).expect("the frame is drawn");
}

fn leave(f: &mut Fixture, timeout: Duration) -> bool {
    f.slot
        .leave_screen(&mut f.host, &mut NoAccessibility, timeout)
}

/// What the backend was asked for, in order: a draw by its clear colour, a purge as `None`.
fn asked(probe: &Probe) -> Vec<Option<Rgba>> {
    let calls = probe.calls.lock().expect("lock");
    let asked = calls.iter().map(|call| match call {
        Call::Draw { clear, .. } => Some(*clear),
        Call::Redraw { .. } | Call::Purge { .. } | Call::PurgeOffScreen { .. } => None,
    });
    asked.collect()
}

#[test]
fn leaving_draws_masked_purges_then_drops() {
    for config in BOTH {
        let mut l = leaving(config, quiet());
        let (fake, probe) = FakeBackend::new();
        show_drawn(&mut l.f, fake, &probe);
        assert!(leave(&mut l.f, WAIT), "the masked frame is completed");
        assert_eq!(asked(&probe), [Some(shown(1)), Some(AWAY), None]);
        assert!(probe.was_dropped.load(Ordering::SeqCst));
        assert!(!l.f.slot.is_attached());
        assert_eq!(
            l.f.events(),
            ["acquire 1", "release 1 backend gone Some(true)"]
        );
    }
}

/// The app leaves while the frame before is still drawn: that one ends, and the masked frame
/// comes after it.
#[test]
fn leaving_waits_for_the_frame_in_flight() {
    let mut l = leaving(|app| app, quiet());
    let (fake, probe) = FakeBackend::new();
    show(&mut l.f, fake.gated(), &probe);
    probe.entered.recv_timeout(WAIT).expect("the draw started");
    let go = probe.go.clone();
    std::thread::scope(|scope| {
        scope.spawn(move || go.send(()).expect("release the draw"));
        assert!(leave(&mut l.f, WAIT));
    });
    assert_eq!(asked(&probe), [Some(shown(1)), Some(AWAY), None]);
}

#[test]
fn a_value_sent_while_away_waits() {
    for config in BOTH {
        let mut l = leaving(config, quiet());
        let (fake, probe) = FakeBackend::new();
        show_drawn(&mut l.f, fake, &probe);
        assert!(!l.f.slot.is_away());
        assert!(leave(&mut l.f, WAIT));
        assert!(l.f.slot.is_away());
        let handed = l.f.host.submitted_frames();
        l.sender.send(9).expect("queued");
        assert!(l.f.host.deliver_plugin(), "its handler runs");
        assert!(!l.f.host.frames_come());
        assert!(!l.f.host.frame(1, &mut NoAccessibility));
        assert_eq!(l.f.host.next_deadline_ns(&NoAccessibility), None);
        assert_eq!(l.f.host.submitted_frames(), handed, "nothing drawn");
        assert_eq!(asked(&probe).len(), 3);

        l.f.slot
            .return_to_screen(&mut l.f.host, &mut NoAccessibility);
        assert!(!l.f.slot.is_away());
        let (fake, probe) = FakeBackend::new();
        show_drawn(&mut l.f, fake, &probe);
        let first = probe.drawn.recv_timeout(WAIT).expect("a frame");
        assert_eq!(first.clear, shown(9), "the first frame is a fresh one");
    }
}

#[test]
fn an_uncommitted_masked_frame_is_told() {
    let (lines, log) = recording_log();
    let mut l = leaving(|app| app, Arc::new(log));
    let (mut fake, probe) = FakeBackend::new();
    // The first frame and the masked one reach no screen.
    fake.unpresented = 2;
    show_drawn(&mut l.f, fake, &probe);
    assert!(!leave(&mut l.f, WAIT));
    assert!(probe.was_dropped.load(Ordering::SeqCst), "detached anyway");
    let lines = crate::testing::lines(&lines);
    assert!(
        lines.contains(&"background_frame=not_completed".to_owned()),
        "{lines:?}"
    );
}

/// A renderer that stopped after its last frame was presented takes no masked frame: the screen
/// holds what it showed before, though no frame waits.
#[test]
fn a_stopped_renderer_completes_no_masked_frame() {
    let mut l = leaving(|app| app, quiet());
    let (mut fake, probe) = FakeBackend::new();
    fake.resize_results = vec![Err(RenderError::SurfaceLost)];
    show_drawn(&mut l.f, fake, &probe);
    l.f.host.resize(Size { w: 2400, h: 1080 });
    probe.dropped.recv_timeout(WAIT).expect("it stopped");
    assert!(!leave(&mut l.f, WAIT));
    assert_eq!(asked(&probe), [Some(shown(1))]);
}

/// The time runs out while an earlier frame is drawn: the caller is told, and the backend is gone
/// before it is, so nothing is drawn later.
#[test]
fn nothing_is_drawn_after_a_late_leave() {
    let (fake, probe) = FakeBackend::new();
    let go = probe.go.clone();
    let late: crate::host::Log = Arc::new(move |line: &str| {
        if line == "background_purge=late" {
            // The backend outlives the wait and ends its draw only now.
            let _ = go.send(());
        }
    });
    let mut l = leaving(|app| app, late);
    show(&mut l.f, fake.gated(), &probe);
    probe.entered.recv_timeout(WAIT).expect("the draw started");
    assert!(!leave(&mut l.f, Duration::ZERO));
    assert!(probe.was_dropped.load(Ordering::SeqCst));
    assert_eq!(asked(&probe).first(), Some(&Some(shown(1))));
    let drawn = asked(&probe).len();
    assert!(!l.f.host.frame(1, &mut NoAccessibility));
    assert_eq!(asked(&probe).len(), drawn);
}

#[test]
fn leaving_with_no_surface_hides_nothing() {
    let mut l = leaving(|app| app, quiet());
    assert!(leave(&mut l.f, Duration::ZERO), "nothing of the app shows");
    assert!(leave(&mut l.f, Duration::ZERO), "nor the second time");
    assert!(l.f.slot.is_away());
}

/// Counts how often the adapter was told to forget the app's tree.
#[derive(Default)]
struct Forgets(u32);

impl AccessibilitySync for Forgets {
    fn sync(&mut self, _app: &mut framebind_core::App, _density: f32, _now_ns: Option<i64>) {}

    fn update(&mut self, _app: &mut framebind_core::App, _density: f32) {}

    fn trees_built(&self) -> u32 {
        0
    }

    fn deadline_ns(&self, _app: &framebind_core::App) -> Option<i64> {
        None
    }

    fn forget_tree(&mut self) {
        self.0 += 1;
    }
}

/// An app that shows a line of text and panics as it leaves the screen.
fn panicking_app() -> AppConfig {
    AppConfig::new(|| {
        |cx: &mut BuildCx| {
            let foreground = cx.env().foreground;
            framebind_core::effect(move || {
                assert!(foreground.get(), "a test's panic as the app leaves");
            });
            cx.text(
                || "Account number 1234".to_owned(),
                || (framebind_text::TextStyle::new(32.0), AWAY),
            )
        }
    })
}

/// A panic in the app's own code as it leaves the screen cuts the move short: the wipe is done all
/// the same, the surface goes, and then the panic goes on to the caller.
#[test]
fn a_panic_while_leaving_still_wipes_and_detaches() {
    for keeps_text in [false, true] {
        let app = match keeps_text {
            false => panicking_app(),
            true => panicking_app().keep_text_in_background(),
        };
        let mut f = Fixture::with_app(app);
        let (fake, probe) = FakeBackend::new();
        show_drawn(&mut f, fake, &probe);
        let paragraphs =
            |f: &mut Fixture| f.host.app_mut().text_painter_mut().cached_paragraphs() > 0;
        assert!(paragraphs(&mut f), "the text is laid out");
        let mut forgets = Forgets::default();
        let left = catch_unwind(AssertUnwindSafe(|| {
            f.slot.leave_screen(&mut f.host, &mut forgets, WAIT)
        }));
        assert!(left.is_err(), "the panic goes on");
        assert_eq!(paragraphs(&mut f), keeps_text, "the text is wiped or kept");
        assert_eq!(forgets.0, u32::from(!keeps_text), "and the tree");
        let purged = asked(&probe).contains(&None);
        assert!(purged, "and what the renderer held");
        assert!(probe.was_dropped.load(Ordering::SeqCst));
        assert!(!f.slot.is_attached() && f.slot.is_away());
        assert!(!f.host.frame(1, &mut NoAccessibility));
    }
}

/// The renderer is told when the call has to be over, before the masked frame is drawn.
#[test]
fn leaving_gives_the_renderer_a_deadline() {
    let mut l = leaving(|app| app, quiet());
    let (fake, probe) = FakeBackend::new();
    show_drawn(&mut l.f, fake, &probe);
    let long = Duration::from_secs(60);
    assert_eq!(
        probe.deadline.time_left(long),
        long,
        "none while it is shown"
    );
    assert!(leave(&mut l.f, WAIT));
    let left = probe.deadline.time_left(long);
    assert!(left <= Duration::from_millis(u64::from(MAX_LEAVE_MS)));
}

/// Draws frames, one ns apart, until the host wants no more, and returns how many draws the backend saw.
fn draw_until_rest(f: &mut Fixture, probe: &Probe) -> usize {
    let started = std::time::Instant::now();
    let mut now = 1;
    while f.host.frame(now, &mut NoAccessibility) {
        assert!(started.elapsed() < WAIT, "the page comes to rest");
        now += 1;
        std::thread::yield_now();
    }
    asked(probe).len()
}

/// Leaves the screen and comes back, with no surface yet.
fn away_and_back(l: &mut Leaving) {
    assert!(leave(&mut l.f, WAIT));
    l.f.slot
        .return_to_screen(&mut l.f.host, &mut NoAccessibility);
}

/// A renderer finds out only at the third frame that the first was refused, and an app at rest draws
/// one: the frames after a return go on until then, each in full, and then the page rests.
#[test]
fn a_return_repaints_until_a_refusal_shows() {
    let mut l = leaving(|app| app, quiet());
    let (fake, first) = FakeBackend::new();
    show_drawn(&mut l.f, fake, &first);
    assert_eq!(draw_until_rest(&mut l.f, &first), 1, "a first show");
    away_and_back(&mut l);
    // The second is what replaces a renderer that stopped.
    for _ in 0..2 {
        let (fake, probe) = FakeBackend::new();
        show_drawn(&mut l.f, fake, &probe);
        let drawn = draw_until_rest(&mut l.f, &probe);
        assert_eq!(drawn, FAILED_FRAME_FOUND_BY as usize);
        assert_eq!(asked(&probe), [Some(shown(1)); 3]);
        assert!(!l.f.host.frame(9_000, &mut NoAccessibility));
        assert_eq!(asked(&probe).len(), drawn, "and rests");
    }
}

#[test]
fn a_refused_return_frame_stops_the_renderer() {
    let mut l = leaving(|app| app, quiet());
    let (fake, first) = FakeBackend::new();
    show_drawn(&mut l.f, fake, &first);
    away_and_back(&mut l);
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Ok(()), Ok(()), Err(RenderError::SurfaceLost)];
    show_drawn(&mut l.f, fake, &probe);
    draw_until_rest(&mut l.f, &probe);
    assert_eq!(l.f.host.presented_frames(), u64::MAX, "the caller sees it");
}

/// With no drawable nothing is committed, and the frames end all the same, with one line in the log.
#[test]
fn a_check_with_no_drawable_ends() {
    let (lines, log) = recording_log();
    let mut l = leaving(|app| app, Arc::new(log));
    let (fake, first) = FakeBackend::new();
    show_drawn(&mut l.f, fake, &first);
    away_and_back(&mut l);
    let (mut fake, probe) = FakeBackend::new();
    fake.unpresented = u32::MAX;
    show_drawn(&mut l.f, fake, &probe);
    let second = 1_000_000_000;
    let wanted: Vec<bool> = (1..=6)
        .map(|s| l.f.host.frame(s * second, &mut NoAccessibility))
        .collect();
    assert_eq!(wanted, [true, true, true, true, false, false]);
    assert_eq!(asked(&probe).len(), 1, "one that waits is not drawn again");
    let lines = crate::testing::lines(&lines);
    let late = lines.iter().filter(|line| *line == "return_check=late");
    assert_eq!(late.count(), 1, "{lines:?}");
}

/// Waits until every frame handed over is counted as committed.
fn settle(f: &Fixture) {
    let started = std::time::Instant::now();
    while f.host.presented_frames() < f.host.submitted_frames() {
        assert!(started.elapsed() < WAIT, "the frames are committed");
        std::thread::yield_now();
    }
}

/// Runs the frames the host asks for by its deadline, each committed before the next, and returns their
/// times.
fn draw_at_deadlines(f: &mut Fixture) -> Vec<i64> {
    let mut times = Vec::new();
    settle(f);
    while let Some(at) = f.host.next_deadline_ns(&NoAccessibility) {
        assert!(times.len() < 9, "they end: {times:?}");
        f.host.frame(at, &mut NoAccessibility);
        settle(f);
        times.push(at);
    }
    times
}

/// A return whose page changed while the app was away: the repaints of the check, then the picture again
/// 100 ms and 300 ms after the last of them, all of the new page.
#[test]
fn a_return_draws_its_changed_page_again_later() {
    let mut l = leaving(|app| app, quiet());
    l.f.host.draw_again_on_new_surfaces();
    let (fake, first) = FakeBackend::new();
    show_drawn(&mut l.f, fake, &first);
    leave(&mut l.f, WAIT);
    l.sender.send(7).expect("queued");
    l.f.slot
        .return_to_screen(&mut l.f.host, &mut NoAccessibility);
    let (fake, probe) = FakeBackend::new();
    show_drawn(&mut l.f, fake, &probe);
    let mut now = 0;
    let mut wanted = true;
    while wanted {
        settle(&l.f);
        now += 16_000_000;
        wanted = l.f.host.frame(now, &mut NoAccessibility);
    }
    let checks = asked(&probe).len();
    assert_eq!(checks, FAILED_FRAME_FOUND_BY as usize, "none more yet");
    let last = 2 * 16_000_000;
    assert_eq!(
        draw_at_deadlines(&mut l.f),
        [last + 100_000_000, last + 300_000_000]
    );
    assert_eq!(asked(&probe), [Some(shown(7)); 5]);
}

/// An app that locks as it hears that it is shown again: the page of before the trip is in no frame of the
/// new surface, so a lost one cannot leave it on the screen.
#[test]
fn a_lock_at_the_return_is_in_its_first_frame() {
    let app = AppConfig::new(|| {
        let page = signal(1_u8);
        move |cx: &mut BuildCx| {
            let foreground = cx.env().foreground;
            let was_away = std::cell::Cell::new(false);
            framebind_core::effect(move || {
                if !foreground.get() {
                    was_away.set(true);
                } else if was_away.take() {
                    page.set(9);
                    framebind_core::wipe_sensitive();
                }
            });
            let root = cx.element();
            cx.bind_visual(root, move || {
                Visual::default().background(shown(page.get()))
            });
            root
        }
    });
    let mut f = Fixture::with_app(app);
    f.host.draw_again_on_new_surfaces();
    let (fake, first) = FakeBackend::new();
    show_drawn(&mut f, fake, &first);
    assert!(leave(&mut f, WAIT));
    f.slot.return_to_screen(&mut f.host, &mut NoAccessibility);
    let (fake, probe) = FakeBackend::new();
    show_drawn(&mut f, fake, &probe);
    draw_until_rest(&mut f, &probe);
    draw_at_deadlines(&mut f);
    let drawn: Vec<Rgba> = asked(&probe).into_iter().flatten().collect();
    assert_eq!(drawn, [shown(9); 5]);
}

/// An adapter that panics when it is told to forget the tree.
struct Stubborn;

impl AccessibilitySync for Stubborn {
    fn sync(&mut self, _app: &mut framebind_core::App, _density: f32, _now_ns: Option<i64>) {}

    fn update(&mut self, _app: &mut framebind_core::App, _density: f32) {}

    fn trees_built(&self) -> u32 {
        0
    }

    fn deadline_ns(&self, _app: &framebind_core::App) -> Option<i64> {
        None
    }

    fn forget_tree(&mut self) {
        panic!("a test's panic in the wipe");
    }
}

/// After a panic in the app, a second one in a step of the wipe keeps no later step from running.
#[test]
fn a_panic_in_the_wipe_skips_one_step() {
    let (lines, log) = recording_log();
    let mut f = Fixture::logging(panicking_app(), Arc::new(log));
    let (fake, probe) = FakeBackend::new();
    show_drawn(&mut f, fake, &probe);
    let left = catch_unwind(AssertUnwindSafe(|| {
        f.slot.leave_screen(&mut f.host, &mut Stubborn, WAIT)
    }));
    assert!(left.is_err(), "the app's panic goes on");
    assert!(asked(&probe).contains(&None), "the purge still ran");
    assert_eq!(f.host.app_mut().text_painter_mut().cached_paragraphs(), 0);
    assert!(!f.host.frame(1, &mut NoAccessibility));
    let lines = crate::testing::lines(&lines);
    let told = lines.iter().filter(|l| *l == "background_wipe=panicked");
    assert_eq!(told.count(), 1, "{lines:?}");
}
