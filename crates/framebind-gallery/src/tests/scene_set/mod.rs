//! The renderer's scene set (S1 to S13 and the calibration scenes) driven through `App`, at both
//! display configurations and in both themes, with time only from the frames. The harness and
//! the checks every scene shares are here; each shape's own checks are in `shapes.rs`, the
//! calibration scenes' in `calibration.rs`.

use framebind_core::testing;
use std::cell::Cell;
use std::ops::Range;
use std::panic::AssertUnwindSafe;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use framebind_core::{App, Rgba, Scene};
use framebind_render::geometry::Size;
use framebind_render::scene::Kind;
use framebind_render::testing::reference::{
    Image, ReferenceAtlases, Rendered, render, render_glass,
};

// The statistics line the List meter shows: its glyphs are part of S1.
use super::{FRAME_NS, MS, Phone, painter, settle_app_with_clear, visible};
use crate::list;
use crate::scene_set::{
    Calibration, Config, Controls, Frame, SAFE_AREA, SceneId, Step, Timer, back_held, view,
};

mod calibration;
mod clamped;
#[cfg(target_os = "windows")]
mod d3d;
mod damage;
mod dim_gate;
mod glass;
#[cfg(target_vendor = "apple")]
mod glass_time;
mod golden;
mod island;
#[cfg(target_vendor = "apple")]
mod metal;
mod opaque;
mod reference;
mod shapes;
mod weights;

/// The themes the set is drawn in, with the word a golden line or a failure names each by.
const THEMES: [(bool, &str); 2] = [(false, "light"), (true, "dark")];

/// The word of `dark`'s theme in [`THEMES`].
fn theme_name(dark: bool) -> &'static str {
    THEMES
        .iter()
        .find(|(listed, _)| *listed == dark)
        .expect("both themes are listed")
        .1
}

/// The reference's image of an empty scene, `w` by `h`, cleared to a dark grey: a plain image
/// for a test to hold or to change pixels of.
fn blank_image(w: u32, h: u32) -> Image {
    render(
        &Scene::default(),
        Rgba(10, 10, 10, 255),
        Size { w, h },
        &ReferenceAtlases::new(),
    )
    .image
}

/// The pixels along one axis whose centres lie in `[start, end)`, cut to `0..limit`. The
/// conversion goes through `i64`, which a finite `f32` fits by saturating, so a far or negative
/// edge cannot wrap.
fn centre_span(start: f32, end: f32, limit: u32) -> Range<u32> {
    let index = |edge: f32| {
        let first_after = (edge - 0.5).ceil() as i64;
        u32::try_from(first_after.clamp(0, i64::from(limit))).unwrap_or(limit)
    };
    index(start)..index(end)
}

/// Every job of the set: each scene at each configuration in each theme, in the order the
/// results of [`each_scene_job`] come in.
fn scene_jobs() -> Vec<(SceneId, Config, bool)> {
    SceneId::ALL
        .into_iter()
        .flat_map(|id| Config::ALL.into_iter().map(move |config| (id, config)))
        .flat_map(|(id, config)| THEMES.map(|(dark, _)| (id, config, dark)))
        .collect()
}

/// Runs `work` once for each scene at each configuration in each theme, and gives the results in
/// the order of those jobs. An `App` stays on the thread that made it, so a job is one thread's
/// whole scene; one thread per core takes the next unclaimed job, and the results are sorted
/// by job, so the order does not depend on which thread finished first.
///
/// A job that panics gives its panic message as the error (the first of the jobs in their
/// order), so the tests that share the result fail with it once and none of them draws again.
fn each_scene_job<T: Send>(
    work: impl Fn(SceneId, Config, bool) -> T + Sync,
) -> Result<Vec<T>, String> {
    let jobs = scene_jobs();
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(jobs.len()) {
            scope.spawn(|| {
                loop {
                    let job = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(id, config, dark)) = jobs.get(job) else {
                        break;
                    };
                    let result = panic_message(|| work(id, config, dark));
                    done.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((job, result));
                }
            });
        }
    });
    let mut results = done.into_inner().unwrap_or_else(PoisonError::into_inner);
    results.sort_by_key(|(job, _)| *job);
    results.into_iter().map(|(_, result)| result).collect()
}

/// `work`'s result, or the message it panicked with. The lock of `each_scene_job` guards only a
/// `push`, so a poisoned lock holds complete results.
fn panic_message<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(AssertUnwindSafe(work)).map_err(|payload| {
        let message = payload
            .downcast_ref::<&str>()
            .map(|m| (*m).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned());
        message.unwrap_or_else(|| "a scene panicked with no message".to_owned())
    })
}

/// Every frame of the set, `measure` drawing the frames of each scene job, in the order of the
/// jobs; the first job that panics gives the error, as in [`each_scene_job`].
fn every_frame<T: Send>(
    measure: impl Fn(SceneId, Config, bool) -> Vec<T> + Sync,
) -> Result<Vec<T>, String> {
    Ok(each_scene_job(measure)?.into_iter().flatten().collect())
}

/// The frames `cell` holds, made by `draw` on the first call: each file keeps a cell of its own,
/// so the set is drawn once for all the tests of that file. A scene that panics leaves one stored
/// error, and every test that reads the cell fails with its message without drawing again.
fn drawn_once<T>(
    cell: &'static OnceLock<Result<Vec<T>, String>>,
    draw: impl FnOnce() -> Result<Vec<T>, String>,
) -> &'static [T] {
    match cell.get_or_init(draw) {
        Ok(all) => all,
        Err(message) => panic!("a scene of the set failed to draw: {message}"),
    }
}

/// One frame of a job as a failure message names it: scene, frame, configuration and theme.
fn frame_key(id: SceneId, frame: &str, config: Config, dark: bool) -> String {
    format!(
        "{} | {frame} | {} | {}",
        id.name(),
        config.name,
        theme_name(dark)
    )
}

/// A scene shown in an `App`, the handles its frames move, and the frame clock.
pub(super) struct Shown {
    app: App,
    controls: Controls,
    now: i64,
    scale: f32,
    surface: Size,
    /// The reference renderer's copy of the glyph atlases, fed by `render` from the app's upload
    /// stream.
    atlases: ReferenceAtlases,
    /// The colour the last frame drawn is cleared to, as `App::frame` reports it.
    pub(super) clear: Rgba,
    /// The time of the first frame drawn for the frame being drawn: a timer set by its steps
    /// counts from there (one set outside a frame waits for the next frame).
    first_frame_ns: Option<i64>,
}

impl Shown {
    /// `id` built at `config`, settled, in the light or dark theme.
    pub(super) fn new(id: SceneId, config: Config, dark: bool) -> Shown {
        Shown::with_controls(id, config, dark, Controls::new)
    }

    /// S7 built with the navigator's blended dim, as [`Shown::new`] builds it otherwise.
    pub(super) fn blended_transition(config: Config, dark: bool) -> Shown {
        Shown::with_controls(SceneId::Transition, config, dark, || Controls {
            blended_dim: true,
            ..Controls::new()
        })
    }

    fn with_controls(
        id: SceneId,
        config: Config,
        dark: bool,
        controls: impl FnOnce() -> Controls + 'static,
    ) -> Shown {
        let slot = Rc::new(Cell::new(None));
        let put = Rc::clone(&slot);
        let mut app = App::new(painter(), move || {
            let controls = controls();
            put.set(Some(controls));
            view(id, controls)
        });
        let controls = slot.get().expect("App::new builds the scene");
        app.set_viewport(config.width_px, config.height_px, config.scale);
        app.set_safe_area(SAFE_AREA);
        let mut shown = Shown {
            app,
            controls,
            now: 0,
            scale: config.scale,
            surface: Size {
                w: config.width_px,
                h: config.height_px,
            },
            atlases: ReferenceAtlases::new(),
            clear: Rgba(0, 0, 0, 255),
            first_frame_ns: None,
        };
        if id == SceneId::List {
            shown = shown.open_list();
        }
        // After the List is open: the gallery's Pages buttons are found in the light theme.
        shown.app.set_system_dark(dark);
        shown
    }

    /// Opens the gallery's List page as the meter does, and points the scroll steps at it.
    fn open_list(self) -> Shown {
        let g = crate::probe().expect("the List scene is the gallery");
        let mut p = Phone {
            app: self.app,
            g,
            now: self.now,
            scale: self.scale,
        };
        p.open(0);
        let state = list::probe().expect("the List page is built");
        Shown {
            app: p.app,
            controls: Controls {
                offset: state.offset,
                ..self.controls
            },
            now: p.now,
            scale: self.scale,
            surface: self.surface,
            atlases: self.atlases,
            clear: self.clear,
            first_frame_ns: None,
        }
    }

    /// `scene`, the frame this app drew last, rendered by the reference over the clear colour
    /// that frame reported. The atlas uploads the app has made since the last call are applied
    /// first, in order, as the render thread hands them to the backend: the stream starts with
    /// a resize, and a region applies only to an atlas that exists, so a render that skipped
    /// them would draw no glyph.
    fn render(&mut self, scene: &Scene) -> Rendered {
        self.apply_uploads();
        render(scene, self.clear, self.surface, &self.atlases)
    }

    /// [`Shown::render`] with the glass pass run: the image of a scene with no glass is the same.
    fn render_glass(&mut self, scene: &Scene) -> Image {
        self.apply_uploads();
        render_glass(scene, self.clear, self.surface, &self.atlases)
    }

    /// Hands the reference's atlases the uploads the app has made since the last call, for a
    /// test that draws with a routing of its own.
    fn apply_uploads(&mut self) {
        let uploads = self.app.text_painter_mut().take_uploads();
        self.atlases.apply(&uploads);
    }

    /// [`settle_app_with_clear`] on this app, keeping the clear colour.
    fn settle(&mut self) -> Scene {
        let (scene, clear) = settle_app_with_clear(&mut self.app, &mut self.now);
        self.clear = clear;
        scene
    }

    /// The frame at `self.now`, if one is wanted; its clear colour is kept.
    fn frame_scene(&mut self) -> Option<Scene> {
        let drawn = self.app.frame(self.now)?;
        self.clear = drawn.clear;
        Some(drawn.scene)
    }

    /// Applies `step`; the last scene it drew, if it drew any.
    fn step(&mut self, step: Step) -> Option<Scene> {
        match step {
            Step::FontScale(s) => self.app.set_font_scale(s),
            Step::BackHeld(fraction) => {
                for event in back_held(fraction) {
                    assert!(self.app.back(event), "the navigator takes {event:?}");
                }
            }
            Step::NextDeadline => {
                let at = self.app.next_deadline_ns().expect("a timer is pending");
                self.now = self.now.max(at);
                self.first_frame_ns.get_or_insert(self.now);
                return self.frame_scene();
            }
            Step::Frames(n) => {
                let mut last = None;
                for _ in 0..n {
                    self.now += FRAME_NS;
                    self.first_frame_ns.get_or_insert(self.now);
                    last = Some(self.frame_scene().expect("the motion goes on"));
                }
                return last;
            }
            scene_step => {
                let (c, scale) = (self.controls, self.scale);
                self.app.update(|| c.apply(scene_step, scale));
            }
        }
        None
    }

    /// Draws `frame`: its steps, then the frames until rest for a frame at rest, or the last
    /// frame its steps drew for a moving one. At rest no frame is wanted one vsync later, and
    /// a timer is pending only where the frame keeps one, due its wait after the first frame
    /// drawn for this frame (within a vsync).
    pub(super) fn draw(&mut self, frame: &Frame) -> Scene {
        self.first_frame_ns = None;
        let mut last = None;
        for &step in frame.steps {
            if let Some(scene) = self.step(step) {
                last = Some(scene);
            }
        }
        if !frame.at_rest {
            return last.expect("a moving frame draws");
        }
        let first = *self.first_frame_ns.get_or_insert(self.now + FRAME_NS);
        let scene = self.settle();
        self.now += FRAME_NS;
        assert!(
            self.app.frame(self.now).is_none(),
            "{}: no frame at rest",
            frame.name
        );
        let deadline = self.app.next_deadline_ns();
        match frame.timer {
            None => assert_eq!(deadline, None, "{}: no timer at rest", frame.name),
            Some(timer) => {
                let due = deadline.expect("the frame's timer is pending");
                let expected = expected_deadline(timer, first);
                assert!(
                    (due - expected).abs() < FRAME_NS && due > self.now,
                    "{}: {timer:?} due at {due} ns, expected {expected}",
                    frame.name
                );
            }
        }
        scene
    }

    /// Time moves to the pending deadline; the scene once it rests again.
    fn after_deadline(&mut self) -> Scene {
        self.step(Step::NextDeadline);
        self.settle()
    }
}

/// When `timer`, set by the steps whose first frame is at `first` ns, is due. The caret's
/// blink and the back gesture's timeout wait their time from there; the spinner steps on a grid
/// of its step on the frame clock, which painted clocks share, so its next step is the next
/// line of that grid.
fn expected_deadline(timer: Timer, first: i64) -> i64 {
    let wait = i64::from(timer.wait_ms()) * MS;
    match timer {
        Timer::Caret | Timer::BackTimeout => first + wait,
        Timer::Spinner => (first / wait + 1) * wait,
    }
}

/// Every frame of a scene with its name, in order.
type Frames = Vec<(&'static str, Scene)>;

/// Every frame of `id`, by name.
fn frames(id: SceneId, config: Config, dark: bool) -> Frames {
    frames_of(&mut Shown::new(id, config, dark), id)
}

/// Every frame of `id`, drawn in `shown`, by name.
fn frames_of(shown: &mut Shown, id: SceneId) -> Frames {
    id.frames()
        .iter()
        .map(|f| (f.name, shown.draw(f)))
        .collect()
}

/// The frame called `name`.
fn named<'a>(frames: &'a Frames, name: &str) -> &'a Scene {
    let found = frames.iter().find(|(n, _)| *n == name);
    &found.unwrap_or_else(|| panic!("no frame {name:?}")).1
}

/// Runs `check` at both configurations in both themes.
fn at_every_config_and_theme(check: impl Fn(Config, bool)) {
    for config in Config::ALL {
        for dark in [false, true] {
            check(config, dark);
        }
    }
}

/// Whether `scene` has a glass surface, drawn as glass or as its fallback.
fn has_glass(scene: &Scene) -> bool {
    scene.instance_counts()[Kind::Glass.index()] > 0
}

/// Everything the scene hands the renderer: its instances and batches. Two scenes with equal
/// fingerprints draw the same.
fn fingerprint(s: &Scene) -> String {
    let i = testing::instances(s);
    format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        i.shadows,
        i.glass,
        i.quads,
        i.lines,
        i.glyphs,
        i.color_glyphs,
        s.batches()
    )
}

/// Where instance `index` of `kind` is painted: its batch's place in draw order, then its
/// index (instances of one batch draw in index order).
fn paint_order(scene: &Scene, kind: Kind, index: usize) -> (usize, usize) {
    let batch = scene
        .batches()
        .iter()
        .position(|b| b.kind == kind && b.range.contains(&(index as u32)))
        .expect("every instance is in a batch");
    (batch, index)
}

/// The area of every visible glyph, in px².
fn glyph_area(scene: &Scene) -> f32 {
    testing::instances(scene)
        .glyphs
        .iter()
        .filter_map(|g| visible(g.bounds, g.clip))
        .map(|b| b[2] * b[3])
        .sum()
}

/// Whether `b` lies wholly inside `outer`, both `[x, y, w, h]`.
fn within(b: [f32; 4], outer: [f32; 4]) -> bool {
    b[0] >= outer[0]
        && b[1] >= outer[1]
        && b[0] + b[2] <= outer[0] + outer[2]
        && b[1] + b[3] <= outer[1] + outer[3]
}

#[test]
fn every_scene_builds_and_settles_at_both_configs_in_both_themes() {
    for id in SceneId::ALL {
        at_every_config_and_theme(|config, dark| {
            let what = format!("{} at {} dark={dark}", id.name(), config.name);
            let prints = |f: Frames| -> Vec<_> { f.iter().map(|(_, s)| fingerprint(s)).collect() };
            let first = prints(frames(id, config, dark));
            let again = prints(frames(id, config, dark));
            assert_eq!(first.len(), id.frames().len(), "{what}");
            assert!(first == again, "{what}: the same frames on a second build");
        });
    }
}

#[test]
fn the_list_scene_is_the_meters_list() {
    let names: Vec<_> = SceneId::List.frames().iter().map(|f| f.name).collect();
    assert_eq!(names, ["top", "scrolled", "scrolled 1 px down"]);
    for dark in [false, true] {
        let f = frames(SceneId::List, Config::PIXEL_6, dark);
        let counts = |name| named(&f, name).instance_counts();
        // The tab bar ends the page: the shorter viewport shows one row and one divider fewer,
        // and the bar adds its background, its line and its chosen pill (before it: 22 quads and
        // 464 glyphs at the top, 24 and 557 scrolled; with it 23 and 443, 23 and 532). The page's
        // search field, chips and avatar rows then give 25 quads and 283 glyphs at the top, 27
        // and 364 scrolled.
        // Dropping the end check of a selected row moved the times and left the counts as they
        // were.
        assert_eq!(counts("top"), [0, 0, 25, 0, 0, 283, 0], "top");
        assert_eq!(counts("scrolled"), [0, 0, 27, 0, 0, 364, 0], "scrolled");
        assert!(
            fingerprint(named(&f, "scrolled")) != fingerprint(named(&f, "scrolled 1 px down")),
            "1 px apart"
        );
    }
}

#[test]
fn scene_ids_and_frames_are_listed_once() {
    let ids = SceneId::ALL;
    assert_eq!(ids.len(), 13 + Calibration::ALL.len());
    for (i, a) in ids.iter().enumerate() {
        assert!(
            ids[i + 1..].iter().all(|b| a != b && a.name() != b.name()),
            "{} is listed once",
            a.name()
        );
        let frames = a.frames();
        assert!(!frames.is_empty(), "{} has frames", a.name());
        for (j, f) in frames.iter().enumerate() {
            assert!(
                frames[j + 1..].iter().all(|g| g.name != f.name),
                "{}: {} is listed once",
                a.name(),
                f.name
            );
        }
    }
    for c in Calibration::ALL {
        assert!(
            ids.contains(&SceneId::Calibration(c)),
            "{c:?} is in the list"
        );
    }
    let configs: Vec<_> = Config::ALL.iter().map(|c| c.name).collect();
    assert_eq!(configs, ["Poco X8 Pro", "Pixel 6"]);
}

#[test]
fn a_centre_span_is_cut_to_its_limit() {
    // Centres at n + 0.5: 10.5 is the first pixel's centre of [10.5, ..) and 40.0 is past 16.
    assert_eq!(centre_span(2.0, 5.0, u32::MAX), 2..5);
    assert_eq!(centre_span(-2.0, 4.0, 16), 0..4);
    assert_eq!(centre_span(10.5, 40.0, 16), 10..16);
    assert_eq!(centre_span(20.0, 40.0, 16), 16..16);
    assert!(centre_span(5.0, 2.0, 16).is_empty());
}
