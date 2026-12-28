//! The core's tests that need no platform: what it asks of the accessibility seam, and the
//! touch, back, purge and frame-report tests, which drive the core with no adapter and no dead
//! keys.

use std::sync::Arc;

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use framebind_render::geometry::Size;
use framebind_text::FontCollection;

use super::*;
use crate::test_support::font;
use crate::testing::{Drawn, FakeBackend, Probe, WAIT, lines, recording_log};
use framebind_core::{
    BackEdge, BackEvent, BuildCx, ElementId, PointerKind, PointerPhase, Signal, View, signal,
};
use framebind_render::backend::TextureUpload;
use framebind_render::color::to_linear_premul;
use framebind_widgets::default_theme;
use std::cell::Cell;
use std::sync::Mutex;

mod back;
mod desktop_input;
mod display;
mod first_draws;
mod frame_report;
mod hover;
mod ime_replace;
mod key_input;
mod keyboard;
mod lost_frame;
mod new_surface;
mod pictures;
mod present_time;
mod purge;
mod touch;
mod viewport;

const SIZE: Size = Size { w: 1080, h: 2400 };
const DENSITY: f32 = 2.75;
const FRAME_NS: i64 = 16_666_667;

/// An adapter that records the calls the core makes.
#[derive(Default)]
struct CountingSync {
    syncs: Vec<Option<i64>>,
    updates: u32,
    forgets: u32,
}

impl AccessibilitySync for CountingSync {
    fn sync(&mut self, _app: &mut App, _density: f32, now_ns: Option<i64>) {
        self.syncs.push(now_ns);
    }

    fn update(&mut self, _app: &mut App, _density: f32) {
        self.updates += 1;
    }

    fn trees_built(&self) -> u32 {
        0
    }

    fn deadline_ns(&self, _app: &App) -> Option<i64> {
        None
    }

    fn forget_tree(&mut self) {
        self.forgets += 1;
    }
}

fn attached_core() -> HostCore {
    attached_core_of(AppConfig::new(framebind_gallery::gallery))
}

fn attached_core_of(config: AppConfig) -> HostCore {
    let (_lines, log) = recording_log();
    let mut core = HostCore::new(FontCollection::single(font()), Arc::new(log), config);
    assert!(core.config(DENSITY, 1.0, 0, false, |_, _| {}));
    let (fake, _probe) = FakeBackend::new();
    core.attach(Box::new(fake), SIZE);
    core
}

#[test]
fn core_frame_calls_sync_once() {
    let mut core = attached_core();
    let mut sync = CountingSync::default();
    core.frame(FRAME_NS, &mut sync);
    assert_eq!(sync.syncs, [Some(FRAME_NS)], "one frame, one sync");
}

#[test]
fn core_frame_in_background_syncs_nothing() {
    let mut core = attached_core();
    let mut sync = CountingSync::default();
    core.foreground(false, &mut sync);
    assert_eq!(
        sync.updates, 1,
        "the tree goes over once if the frame built none"
    );
    assert_eq!(sync.forgets, 1, "the move replaces the adapter once");
    let after_move = sync.syncs.len();
    assert!(!core.frame(2 * FRAME_NS, &mut sync));
    assert_eq!(sync.syncs.len(), after_move, "no frame, no sync");
}

#[test]
fn a_core_without_an_adapter_has_no_deadline() {
    let mut core = attached_core();
    core.frame(FRAME_NS, &mut NoAccessibility);
    assert!(core.next_deadline_ns(&NoAccessibility).is_none());
    assert_eq!(NoAccessibility.trees_built(), 0);
}

#[test]
fn a_core_without_dead_keys_takes_a_touch() {
    let mut core = attached_core();
    let down = PointerSample::new(ACTION_DOWN, 0, TOOL_TYPE_FINGER, 100.0, 100.0, FRAME_NS);
    core.touch(down, &mut NoAccent);
    let phases: Vec<_> = core.sent.iter().map(|e| e.phase).collect();
    assert_eq!(phases, [PointerPhase::Cancel, PointerPhase::Down]);
}

/// An adapter whose build runs app code that panics.
#[derive(Default)]
struct PanickingSync {
    forgets: u32,
}

impl AccessibilitySync for PanickingSync {
    fn sync(&mut self, _app: &mut App, _density: f32, _now_ns: Option<i64>) {
        panic!("a field's config fails");
    }

    fn update(&mut self, _app: &mut App, _density: f32) {}

    fn trees_built(&self) -> u32 {
        0
    }

    fn deadline_ns(&self, _app: &App) -> Option<i64> {
        None
    }

    fn forget_tree(&mut self) {
        self.forgets += 1;
    }
}

/// The app counts the frame as drawn once it has returned it, so what runs after must not take it.
#[test]
fn a_panic_after_the_app_s_frame_does_not_lose_it() {
    let mut core = attached_core();
    let framed = catch_unwind(AssertUnwindSafe(|| {
        core.frame(FRAME_NS, &mut PanickingSync::default())
    }));
    assert!(framed.is_err(), "the panic goes on");
    assert_eq!(core.submitted_frames(), 1);
}

/// An app whose effects write `font` and `dark` to `order` when those settings change.
fn recording_app(order: &Rc<RefCell<Vec<&'static str>>>) -> AppConfig {
    let order = Rc::clone(order);
    AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            let (font, dark) = (Rc::clone(&order), Rc::clone(&order));
            framebind_core::effect(move || {
                env.font_scale.get();
                font.borrow_mut().push("font");
            });
            framebind_core::effect(move || {
                env.system_dark.get();
                dark.borrow_mut().push("dark");
            });
            cx.element()
        }
    })
}

#[test]
fn config_runs_the_density_step_before_font_and_dark() {
    let order = Rc::new(RefCell::new(Vec::new()));
    let (_lines, log) = recording_log();
    let mut core = HostCore::new(
        FontCollection::single(font()),
        Arc::new(log),
        recording_app(&order),
    );
    order.borrow_mut().clear();
    let seen = Rc::clone(&order);
    let changed = core.config(DENSITY, 1.5, 0, true, |_, density| {
        assert_eq!(density, DENSITY);
        seen.borrow_mut().push("density");
    });
    assert!(changed);
    assert_eq!(*order.borrow(), ["density", "font", "dark"]);
}

// ---- what the moved tests drive ----

/// The core with no accessibility adapter and no dead keys: the object the touch, back, purge
/// and frame-report tests drive.
struct TestHost {
    core: HostCore,
}

impl TestHost {
    fn new(fonts: FontCollection, log: Log, config: AppConfig) -> TestHost {
        TestHost {
            core: HostCore::new(fonts, log, config),
        }
    }

    fn config(
        &mut self,
        density: f32,
        font_scale: f32,
        font_weight_adjustment: i32,
        dark: bool,
    ) -> bool {
        self.core
            .config(density, font_scale, font_weight_adjustment, dark, |_, _| {})
    }

    fn attach(&mut self, backend: Box<dyn RenderBackend>, size: Size) {
        self.core.attach(backend, size);
    }

    fn detach(&mut self) {
        self.core.detach();
    }

    fn frame(&mut self, now_ns: i64) -> bool {
        self.core.frame(now_ns, &mut NoAccessibility)
    }

    fn next_deadline_ns(&self) -> Option<i64> {
        self.core.next_deadline_ns(&NoAccessibility)
    }

    fn touch(&mut self, sample: PointerSample) -> bool {
        self.core.touch(sample, &mut NoAccent)
    }

    fn back(&mut self, kind: i32, fraction: f32, edge: i32) -> bool {
        self.core.back(kind, fraction, edge, &mut NoAccent)
    }

    fn can_go_back(&self) -> bool {
        self.core.can_go_back()
    }

    fn foreground(&mut self, foreground: bool) {
        self.core.foreground(foreground, &mut NoAccessibility);
    }

    fn submitted_frames(&self) -> u64 {
        self.core.submitted_frames()
    }

    fn deliver_plugin(&mut self) -> bool {
        self.core.deliver_plugin()
    }

    fn set_frame_stats_logged(&mut self, on: bool) {
        self.core.set_frame_stats_logged(on);
    }
}

/// The app the tests run: the widget gallery.
fn gallery() -> AppConfig {
    AppConfig::new(framebind_gallery::gallery)
}

fn host_with(config: AppConfig) -> (TestHost, Arc<Mutex<Vec<String>>>) {
    let (log_lines, log) = recording_log();
    (
        TestHost::new(FontCollection::single(font()), Arc::new(log), config),
        log_lines,
    )
}

/// A host as the platform sets it up: configured, then given a surface.
fn attached() -> (TestHost, Probe, Arc<Mutex<Vec<String>>>) {
    attached_with(gallery())
}

/// [`attached`] with `config`'s app instead of the gallery.
fn attached_with(config: AppConfig) -> (TestHost, Probe, Arc<Mutex<Vec<String>>>) {
    let (mut host, log_lines) = host_with(config);
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    (host, probe, log_lines)
}

/// Frame `n` and what was drawn. Waits for the draw: a packet submitted while another is
/// pending replaces it, so back-to-back frames may be merged.
fn draw(host: &mut TestHost, probe: &Probe, n: i64) -> (bool, Drawn) {
    let wanted = host.frame(n * FRAME_NS);
    (wanted, probe.drawn.recv_timeout(WAIT).expect("frame drawn"))
}

/// Bounds of the quads filled with `role(theme)`, in paint order.
fn filled(d: &Drawn, c: framebind_core::Rgba) -> Vec<[f32; 4]> {
    let fill = to_linear_premul(c);
    d.quads
        .iter()
        .filter(|(_, f)| *f == fill)
        .map(|(b, _)| *b)
        .collect()
}

/// The middle of the Dark segment of the home screen's theme control. The control's track is
/// the widest quad on `SegmentTrack`: the pages' icon tiles in the list below it paint with the
/// same role but are small squares, whatever their number and order. The three segments are
/// equal, so the last one's middle is five sixths of the way along the track.
fn dark_segment(d: &Drawn) -> (f32, f32) {
    let track = filled(d, default_theme(false).colors.segment_track)
        .into_iter()
        .max_by(|a, b| a[2].total_cmp(&b[2]))
        .expect("the home screen has a theme control");
    (track[0] + track[2] * 5.0 / 6.0, track[1] + track[3] / 2.0)
}

/// A finger event at time 1 ns.
fn touch(host: &mut TestHost, action: i32, id: i32, x: f32, y: f32) -> bool {
    host.touch(PointerSample::new(action, id, TOOL_TYPE_FINGER, x, y, 1))
}

/// Starts an animation that runs until stopped, so every frame wants the next.
fn animate(host: &mut TestHost) -> framebind_core::Ticker {
    host.core.app.update(|| {
        let t = framebind_core::ticker(|_| true);
        t.start();
        t
    })
}

fn center(b: [f32; 4]) -> (f32, f32) {
    (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0)
}
