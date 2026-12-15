use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use framebind_render::backend::RenderError;
use framebind_render::renderer_config::{RendererConfig, RendererStage, StageChoice};
use framebind_text::FontCollection;

use super::*;
use crate::app_config::AppConfig;
use crate::host::{HostCore, NoAccessibility};
use crate::test_support::font;
use crate::testing::{FakeBackend, Probe, recording_log};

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
        let (_, log) = recording_log();
        let mut host = HostCore::new(FontCollection::single(font()), Arc::new(log), app);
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

/// O-156: a null `Surface` reference never reaches `ANativeWindow_fromSurface`: no window, and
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
