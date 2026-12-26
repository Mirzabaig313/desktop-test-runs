//! The gallery driven through an `App` at a phone's size, checked at the `Scene` level.

use framebind_core::testing;
use std::sync::{Arc, Mutex};

use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BackEvent, Edges, FlingConfig, FlingCurve, PointerEvent, PointerPhase, Rgba, Scene,
    TextPainter, View,
};
use framebind_render::color::to_linear_premul;
use framebind_text::{ChainFont, FaceName, Font, FontCollection};
use framebind_widgets::{Navigator, default_theme};

use crate::drawing;
use crate::{Gallery, Page, color_line, gallery, probe};

/// The test binary's allocator: it counts the heap operations a test thread makes inside
/// `framebind_test::heap::count`, and passes every call on to the system allocator.
#[global_allocator]
static HEAP: framebind_test::heap::CountingAllocator = framebind_test::heap::CountingAllocator;

const FONT: &[u8] = include_bytes!("../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");
/// framebind-text's test fixture: a Latin-only subset of the font above.
const LATIN: &[u8] = include_bytes!("../../../framebind-text/tests/fixtures/MPLUS1p-Latin.ttf");
/// A subset of Noto Color Emoji (COLRv1) with the emoji the Text page shows.
const COLRV1: &[u8] =
    include_bytes!("../../../framebind-text/tests/fixtures/NotoColorEmoji-COLRv1-subset.ttf");

/// A 1080×2400 px phone at density 2.75 (about 393×873 dp).
const W: u32 = 1080;
const H: u32 = 2400;
const SCALE: f32 = 2.75;
/// Typical edge-to-edge system bars: a status bar and a gesture handle, in dp.
const SAFE: Edges = Edges {
    top: 48.0,
    end: 0.0,
    bottom: 24.0,
    start: 0.0,
};
/// The tab bar's height above the gesture inset, in dp, and the top of its box (the bar and the
/// inset under it) at the phone's size, in px. The page ends at that line: `page_quads` and
/// `page_parts` leave out what lies below it, which is the bar. They are for a page at
/// `phone()`'s size; a lab frame and a phone of another size use `quads` and `visible_parts`.
const BAR_DP: f32 = 80.0;
const BAR_TOP_PX: f32 = H as f32 - (BAR_DP + SAFE.bottom) * SCALE;
const FRAME_NS: i64 = 16_666_667;
const MS: i64 = 1_000_000;

/// Whether a box (`[x, y, w, h]`, px) is part of the page, above the tab bar.
fn above_the_bar(b: &[f32; 4]) -> bool {
    b[1] < BAR_TOP_PX - 0.5
}

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// The chain a phone's system fonts give, shortened (the fixture chain of framebind-text's
/// tests), with the files `load` has.
fn system_like_fonts(load: impl FnMut(&str) -> Option<Vec<u8>> + Send + 'static) -> FontCollection {
    let font = |file: &str, index, langs: &[&str]| {
        let langs = langs.iter().map(|&l| l.to_owned()).collect();
        ChainFont::new(file.to_owned(), FaceName::Index(index), langs)
    };
    let cjk = "NotoSansCJK-Regular.ttc";
    let fallbacks = vec![
        font("NotoNaskhArabicUI-Regular.ttf", 0, &["und-Arab"]),
        font("NotoSansEthiopic-VF.ttf", 0, &["und-Ethi"]),
        font("NotoSansHebrew-Regular.ttf", 0, &["und-Hebr"]),
        font("NotoSansThaiUI-Regular.ttf", 0, &["und-Thai"]),
        font(cjk, 2, &["zh-Hans"]),
        font(cjk, 3, &["zh-Hant", "zh-Bopo"]),
        font(cjk, 0, &["ja"]),
        font(cjk, 1, &["ko"]),
        font("NotoColorEmoji.ttf", 0, &["und-Zsye"]),
        font("NotoSansSymbols-Regular-Subsetted2.ttf", 0, &["und-Zsym"]),
    ];
    let primary = font("Roboto-Regular.ttf", 0, &[]);
    FontCollection::from_chain(primary, fallbacks, None, load).expect("fixture fonts")
}

/// [`system_like_fonts`] with the Latin subset as Roboto and the full font as Noto Sans CJK
/// (and as the emoji font); every other file is missing. The log lists every file read.
fn fallback_painter() -> (TextPainter, Arc<Mutex<Vec<String>>>) {
    let reads = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&reads);
    let load = move |file: &str| {
        log.lock().expect("log").push(file.to_owned());
        match file {
            "Roboto-Regular.ttf" => Some(LATIN.to_vec()),
            "NotoSansCJK-Regular.ttc" | "NotoColorEmoji.ttf" => Some(FONT.to_vec()),
            _ => None,
        }
    };
    let fonts = system_like_fonts(load);
    (TextPainter::with_collection(fonts), reads)
}

/// Like `fallback_painter`, but the emoji font is the COLRv1 fixture.
fn colrv1_painter() -> TextPainter {
    let load = |file: &str| match file {
        "Roboto-Regular.ttf" => Some(LATIN.to_vec()),
        "NotoSansCJK-Regular.ttc" => Some(FONT.to_vec()),
        "NotoColorEmoji.ttf" => Some(COLRV1.to_vec()),
        _ => None,
    };
    let fonts = system_like_fonts(load);
    TextPainter::with_collection(fonts)
}

/// An app showing the gallery, its state, and the time of the latest event or frame.
struct Phone {
    app: App,
    g: Gallery,
    now: i64,
    /// The app's px per dp, which the accessibility tree's dp boxes are turned to px with.
    scale: f32,
}

fn phone() -> Phone {
    phone_with(painter(), W, H, SAFE)
}

fn phone_with(painter: TextPainter, w: u32, h: u32, safe: Edges) -> Phone {
    let app = app_on(gallery, painter, w, h, safe);
    let g = probe().expect("App::new builds the gallery");
    Phone {
        app,
        g,
        now: 0,
        scale: SCALE,
    }
}

/// An app on `root` at a phone's size. A root that starts on a lab frame builds no shell, so
/// there is no [`Phone`] for it until the shell is built.
fn app_on<V: View>(
    root: impl FnOnce() -> V,
    painter: TextPainter,
    w: u32,
    h: u32,
    safe: Edges,
) -> App {
    let mut app = App::new(painter, root);
    app.set_viewport(w, h, SCALE);
    app.set_safe_area(safe);
    app
}

/// How many screens `nav` holds, read inside `app`.
fn navigator_depth(app: &mut App, nav: Navigator) -> usize {
    app.update(|| nav.depth())
}

impl Phone {
    /// The next frame, one vsync after the previous event or frame.
    fn frame(&mut self) -> Option<Scene> {
        self.now += FRAME_NS;
        self.app.frame(self.now).map(|f| f.scene)
    }

    /// Frames until nothing moves; the last scene drawn.
    ///
    /// # Panics
    ///
    /// When frames are still wanted after 10 s of them: every test that settles proves the
    /// app goes idle.
    fn settle(&mut self) -> Scene {
        settle_app(&mut self.app, &mut self.now)
    }

    fn touch(&mut self, phase: PointerPhase, x: f32, y: f32, dt_ms: i64) {
        touch_app(&mut self.app, &mut self.now, phase, x, y, dt_ms);
    }

    /// Plays the Android host's two calls for a soft keyboard `dp` high at `phone()`'s bars (0:
    /// none shown): the safe area's bottom is the larger of the gesture inset and the keyboard,
    /// as `nativeInsets` sends it, and the keyboard's inset is set on its own
    /// (`nativeKeyboardInset`). No frame is drawn.
    fn keyboard(&mut self, dp: f32) {
        self.app.set_safe_area(Edges {
            bottom: SAFE.bottom.max(dp),
            ..SAFE
        });
        self.app.set_keyboard_inset(dp);
    }

    fn tap(&mut self, b: [f32; 4]) {
        let (x, y) = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
        self.touch(PointerPhase::Down, x, y, 1);
        self.touch(PointerPhase::Up, x, y, 30);
    }

    /// A drag from `from` to `to` (px) in `steps` moves `ms_per_step` apart, then a lift.
    fn drag(&mut self, from: (f32, f32), to: (f32, f32), steps: u32, ms_per_step: i64) {
        drag_app(&mut self.app, &mut self.now, from, to, steps, ms_per_step);
    }

    fn depth(&mut self) -> usize {
        navigator_depth(&mut self.app, self.g.nav)
    }

    /// Taps the `i`th row of the home screen's Pages list, scrolling the home screen to it first,
    /// and lets the page slide in.
    fn open(&mut self, i: usize) -> Scene {
        self.settle();
        let title = Page::ALL[i].title();
        let offset = self.g.home_offset;
        let scrolled = self.app.update(|| offset.get_untracked());
        let row = self.show_page_row(title);
        self.tap(row);
        self.settle();
        // The home screen under the page stays where it was when the test started.
        self.app.update(|| offset.set(scrolled));
        self.settle()
    }

    /// The box (`[x, y, w, h]`, px) of the Pages row named `title`, with the home screen
    /// scrolled down by 60 dp at a time until the row is whole on screen: a row below the fold
    /// is not in the accessibility tree.
    fn show_page_row(&mut self, title: &str) -> [f32; 4] {
        let offset = self.g.home_offset;
        let mut last = f32::NAN;
        loop {
            let tree = self.app.accessibility_tree();
            let named = tree
                .nodes
                .iter()
                .any(|(_, n)| n.role() == accesskit::Role::ListItem && n.label() == Some(title));
            if named {
                let row = node_box(self, accesskit::Role::ListItem, title);
                if row[3] >= ROW_DP * self.scale - 1.0 {
                    return row;
                }
            }
            let now = self.app.update(|| offset.get_untracked());
            assert!(now != last, "the Pages row {title} never shows whole");
            last = now;
            self.app.update(|| offset.set(now + 60.0));
            self.settle();
        }
    }
}

/// A Pages row is 68 dp tall at the default font scale; a row cut by the screen's edge is less.
const ROW_DP: f32 = 68.0;

/// One touch event on `app`, `dt_ms` after `now`, which moves to it ([`Phone::touch`]).
fn touch_app(app: &mut App, now: &mut i64, phase: PointerPhase, x: f32, y: f32, dt_ms: i64) {
    *now += dt_ms * MS;
    app.pointer(PointerEvent::touch(phase, 0, x, y, *now));
}

/// A drag from `from` to `to` (px) on `app` in `steps` moves `ms_per_step` apart, then a lift
/// ([`Phone::drag`]).
fn drag_app(
    app: &mut App,
    now: &mut i64,
    from: (f32, f32),
    to: (f32, f32),
    steps: u32,
    ms_per_step: i64,
) {
    touch_app(app, now, PointerPhase::Down, from.0, from.1, 1);
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        touch_app(app, now, PointerPhase::Move, x, y, ms_per_step);
    }
    touch_app(app, now, PointerPhase::Up, to.0, to.1, ms_per_step);
}

/// Frames of `app`, one vsync apart from `now`, until nothing moves; the last scene drawn
/// ([`Phone::settle`]).
///
/// # Panics
///
/// When frames are still wanted after 10 s of them: every test that settles proves the app
/// goes idle.
fn settle_app(app: &mut App, now: &mut i64) -> Scene {
    settle_app_with_clear(app, now).0
}

/// [`settle_app`], with the colour the last frame's surface is cleared to.
fn settle_app_with_clear(app: &mut App, now: &mut i64) -> (Scene, Rgba) {
    let mut last = None;
    let mut idle = false;
    for _ in 0..600 {
        *now += FRAME_NS;
        match app.frame(*now) {
            Some(f) => {
                let wants_next = f.wants_next;
                last = Some((f.scene, f.clear));
                if !wants_next {
                    idle = true;
                    break;
                }
            }
            None => {
                idle = true;
                break;
            }
        }
    }
    assert!(
        idle,
        "the app never went idle: frames still wanted after 10 s"
    );
    if let Some(drawn) = last {
        return drawn;
    }
    // Nothing changed: draw the current state for the caller to look at.
    app.repaint_all();
    *now += FRAME_NS;
    let drawn = app.frame(*now).expect("invalidated");
    (drawn.scene, drawn.clear)
}

/// `[x, y, w, h]` in physical px of every quad filled with `c`, in paint order.
fn quads(scene: &Scene, c: Rgba) -> Vec<[f32; 4]> {
    let fill = to_linear_premul(c);
    testing::instances(scene)
        .quads
        .iter()
        .filter(|q| q.fill == fill)
        .map(|q| q.bounds)
        .collect()
}

/// [`quads`] of a page at `phone()`'s size, without the tab bar's.
fn page_quads(scene: &Scene, c: Rgba) -> Vec<[f32; 4]> {
    let mut found = quads(scene, c);
    found.retain(above_the_bar);
    found
}

/// `[x, y, w, h]` in physical px of the one node with `role` named `name`, from the
/// accessibility tree as it is now.
fn node_box(p: &mut Phone, role: accesskit::Role, name: &str) -> [f32; 4] {
    let tree = p.app.accessibility_tree();
    let found: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == role && n.label() == Some(name))
        .collect();
    assert_eq!(found.len(), 1, "one {role:?} named {name}");
    let r = found[0].1.bounds().expect("a node with bounds");
    let s = f64::from(p.scale);
    [
        (r.x0 * s) as f32,
        (r.y0 * s) as f32,
        ((r.x1 - r.x0) * s) as f32,
        ((r.y1 - r.y0) * s) as f32,
    ]
}

/// `[x, y, w, h]` in physical px of the theme control's segment named `name`, from the
/// accessibility tree as it is now.
fn theme_segment(p: &mut Phone, name: &str) -> [f32; 4] {
    node_box(p, accesskit::Role::RadioButton, name)
}

/// Bounds of the cards painted: the quads on `Surface` with a `Separator` line (a Tonal button
/// has an `Outline` line, a list row none).
fn card_quads(scene: &Scene) -> Vec<[f32; 4]> {
    let c = default_theme(false).colors;
    let (fill, line) = (to_linear_premul(c.surface), to_linear_premul(c.separator));
    testing::instances(scene)
        .quads
        .iter()
        .filter(|q| q.fill == fill && q.border == line)
        .map(|q| q.bounds)
        .collect()
}

/// The Tonal buttons painted, in paint order: the quads on the look's tonal fill with the
/// `Outline` hairline. A card has the same fill in the light theme and a `Separator` line.
fn tonal(scene: &Scene, dark: bool) -> Vec<[f32; 4]> {
    let t = default_theme(dark);
    let (fill, line) = (t.colors.get(t.controls.tonal_fill), t.colors.outline);
    let (fill, line) = (to_linear_premul(fill), to_linear_premul(line));
    testing::instances(scene)
        .quads
        .iter()
        .filter(|q| q.fill == fill && q.border == line)
        .map(|q| q.bounds)
        .collect()
}

/// The part of `b` inside `clip`, both `[x, y, w, h]`; `None` when nothing of it shows.
fn visible(b: [f32; 4], clip: [f32; 4]) -> Option<[f32; 4]> {
    let x0 = b[0].max(clip[0]);
    let y0 = b[1].max(clip[1]);
    let x1 = (b[0] + b[2]).min(clip[0] + clip[2]);
    let y1 = (b[1] + b[3]).min(clip[1] + clip[3]);
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
}

/// Every visible part of every quad and glyph (shadows spread past their boxes).
fn visible_parts(scene: &Scene) -> Vec<[f32; 4]> {
    let inst = testing::instances(scene);
    let quads = inst.quads.iter().map(|q| (q.bounds, q.clip));
    let glyphs = inst.glyphs.iter().map(|g| (g.bounds, g.clip));
    let color = inst.color_glyphs.iter().map(|g| (g.bounds, g.clip));
    quads
        .chain(glyphs)
        .chain(color)
        .filter_map(|(b, c)| visible(b, c))
        .collect()
}

/// [`visible_parts`] of a page at `phone()`'s size, without the tab bar's.
fn page_parts(scene: &Scene) -> Vec<[f32; 4]> {
    let mut found = visible_parts(scene);
    found.retain(above_the_bar);
    found
}

fn inside(b: [f32; 4], x0: f32, y0: f32, x1: f32, y1: f32) -> bool {
    let ok = |v: f32| v.is_finite();
    let eps = 0.01;
    b.iter().all(|&v| ok(v))
        && b[2] >= 0.0
        && b[3] >= 0.0
        && b[0] >= x0 - eps
        && b[1] >= y0 - eps
        && b[0] + b[2] <= x1 + eps
        && b[1] + b[3] <= y1 + eps
}

/// How many glyphs of `scene` are drawn with a colour that is not fully transparent.
fn visible_glyphs(scene: &Scene) -> usize {
    testing::instances(scene)
        .glyphs
        .iter()
        .filter(|g| g.color[3] > 0.0)
        .count()
}

/// The lowest visible glyph's bottom edge, in px.
fn lowest_glyph(scene: &Scene) -> f32 {
    testing::instances(scene)
        .glyphs
        .iter()
        .filter_map(|g| visible(g.bounds, g.clip))
        .map(|b| b[1] + b[3])
        .fold(0.0, f32::max)
}

#[test]
fn gallery_builds_and_paints_at_phone_size() {
    let mut p = phone();
    let frame = p.app.frame(0).expect("first frame");
    assert!(!frame.scene.is_empty());
    let light = default_theme(false).colors;
    assert_eq!(frame.clear, light.background);
    let inst = testing::instances(&frame.scene);
    let (w, h) = (W as f32, H as f32);
    // The page background covers the whole viewport, under the system bars too, as the clear
    // colour: no quad draws it again.
    assert!(quads(&frame.scene, light.background).is_empty());
    // Everything that shows stays inside the safe area: the home screen scrolls under a clip,
    // and the content stays above the gesture handle.
    let (top, bottom) = (SAFE.top * SCALE, h - SAFE.bottom * SCALE);
    let parts = page_parts(&frame.scene);
    for b in &parts {
        assert!(inside(*b, 0.0, top, w, bottom), "{b:?}");
    }
    // A card is a 1 dp line with no shadow: the counter and theme cards and the pages group.
    let line = to_linear_premul(light.separator);
    let cards = inst
        .quads
        .iter()
        .filter(|q| q.radii == [16.0 * SCALE; 4] && q.border == line)
        .count();
    assert!(cards >= 3, "counter, theme and pages: {cards}");
    // A resting card casts no shadow; the Theme control's thumb and the switch's knob have their own small ones.
    assert_eq!(
        inst.shadows.len(),
        2,
        "only the thumb and the knob cast one"
    );
    assert!(inst.glyphs.len() > 200, "{} glyphs", inst.glyphs.len());
    // The Filled "Add one" is the only filled button on Home.
    assert_eq!(quads(&frame.scene, light.primary_fill).len(), 1);
    // Reset is the only Tonal button on Home.
    assert_eq!(tonal(&frame.scene, false).len(), 1);
}

#[test]
fn gallery_builds_before_the_host_sent_anything() {
    let mut app = App::new(painter(), gallery);
    app.set_viewport(W, H, SCALE);
    assert!(!app.frame(0).expect("first frame").scene.is_empty());
}

#[test]
fn counter_increments_on_tap() {
    let mut p = phone();
    let frame = p.settle();
    let c = default_theme(false).colors;
    let plus = quads(&frame, c.primary)[0];
    // The only Tonal button on Home.
    let reset = tonal(&frame, false)[0];
    let glyphs = |s: &Scene| {
        testing::instances(s)
            .glyphs
            .iter()
            .map(|g| g.uv)
            .collect::<Vec<_>>()
    };
    let before = glyphs(&frame);
    let count = p.g.count;

    p.tap(plus);
    assert_eq!(p.app.update(|| count.get_untracked()), 1);
    let after = p.settle();
    assert_ne!(glyphs(&after), before, "the number changed on screen");
    p.tap(plus);
    p.tap(plus);
    assert_eq!(p.app.update(|| count.get_untracked()), 3);

    p.settle();
    p.tap(reset);
    assert_eq!(p.app.update(|| count.get_untracked()), 0);
    let reset_frame = p.settle();
    assert_eq!(glyphs(&reset_frame), before, "back to 0");
}

/// Where Home's controls are at font scale 1, which the host tests and the device scripts
/// tap and rely on: `[x, y, w, h]` in px of "Add one", Reset, the Dark segment, the Reduce
/// motion row and the List row, and the scroll range in dp. The Soft redesign's Home
/// (task 11) re-recorded it on purpose: the Pages buttons are rows of a grouped list below the
/// Counter and Theme cards, so the old entries (the page buttons, +1) are gone.
#[test]
fn home_controls_stay_where_the_scripts_tap() {
    let mut p = phone();
    let home = p.settle();
    let c = default_theme(false).colors;
    let got = [
        quads(&home, c.primary)[0],
        tonal(&home, false)[0],
        theme_segment(&mut p, "Dark"),
        node_box(&mut p, accesskit::Role::Switch, "Reduce motion"),
        node_box(&mut p, accesskit::Role::ListItem, "List"),
    ];
    let offset = p.g.home_offset;
    p.app.update(|| offset.set(1e6));
    p.settle();
    let range = p.app.update(|| offset.get_untracked());
    let before: [[f32; 4]; 5] = [
        // Add one and Reset.
        [88.0, 610.5, 245.53375, 121.0],
        [355.53375, 610.5, 199.49875, 121.0],
        // The Dark segment of the theme control, then the Reduce motion row.
        [690.6666, 951.5, 290.33334, 93.5],
        [44.0, 1102.75, 992.0, 187.0],
        // The List row.
        [44.0, 1460.25, 992.0, 187.0],
    ];
    assert_eq!(got, before);
    // 80 dp more than before the tab bar, which takes that much of the page; 69 dp (a row and its
    // separator) more since the Lists row, 69 more since the Desktop row, and 69 more since the
    // Images row.
    assert_eq!(range, 617.2727, "the home screen's height");
}

#[test]
fn theme_override_wins_over_system() {
    let mut p = phone();
    let (light, dark) = (default_theme(false).colors, default_theme(true).colors);
    p.app.set_system_dark(true);
    let frame = p.app.frame(0).expect("first frame");
    assert_eq!(frame.clear, dark.background, "follows the system at first");
    p.settle();
    let [follow, light_b, dark_b] =
        ["System", "Light", "Dark"].map(|name| theme_segment(&mut p, name));
    assert!(
        follow[1] == light_b[1] && light_b[1] == dark_b[1],
        "the theme control's row: {follow:?} {light_b:?} {dark_b:?}"
    );

    p.tap(light_b);
    let clear = |p: &mut Phone| {
        p.app.repaint_all();
        p.now += FRAME_NS;
        p.app.frame(p.now).expect("invalidated").clear
    };
    assert_eq!(clear(&mut p), light.background);
    // The system switching back and forth does not undo the choice.
    p.app.set_system_dark(false);
    p.app.set_system_dark(true);
    assert_eq!(clear(&mut p), light.background);
    // Nor does a direct write of `dark`: the theme rule undoes it in the same flush.
    let env = p.g.env;
    p.app.update(|| env.dark.set(true));
    assert_eq!(clear(&mut p), light.background);

    p.tap(follow);
    assert_eq!(clear(&mut p), dark.background);
    p.app.set_system_dark(false);
    assert_eq!(clear(&mut p), light.background);

    p.tap(dark_b);
    assert_eq!(clear(&mut p), dark.background);
}

#[test]
fn only_the_lab_page_shows_the_stats_line() {
    let mut p = phone();
    assert!(!p.app.shows_frame_stats(), "Home shows no line");
    for page in 0..Page::ALL.len() {
        p.open(page);
        let lab = page == Page::Lab.index();
        assert_eq!(p.app.shows_frame_stats(), lab, "page {page}");
        p.app
            .set_frame_stats("ui 0.31 ms · render 0.12 ms · gpu 0.09 ms".to_owned());
        p.now += FRAME_NS;
        // A page with no line has nothing that reads it, so the line paints no frame.
        assert_eq!(p.app.frame(p.now).is_some(), lab, "page {page}");
        p.app.set_frame_stats(String::new());
        assert!(p.app.back(BackEvent::Invoked));
        p.settle();
    }
}

/// The placeholder has the same three labels as the host's line, with `--` for each number.
#[test]
fn the_placeholder_has_three_labels_no_numbers() {
    assert_eq!(crate::NO_STATS, "ui -- ms · render -- ms · gpu -- ms");
}

#[test]
fn theme_mode_is_the_dark_override() {
    use crate::ThemeMode;
    for (mode, over) in [
        (ThemeMode::System, None),
        (ThemeMode::Light, Some(false)),
        (ThemeMode::Dark, Some(true)),
    ] {
        assert_eq!(mode.dark_override(), over);
        assert_eq!(ThemeMode::from_override(over), mode);
        for system in [false, true] {
            assert_eq!(mode.is_dark(system), over.unwrap_or(system));
        }
    }
}

#[test]
fn safe_area_ignores_bad_values() {
    let mut p = phone();
    p.app.set_safe_area(Edges {
        top: f32::NAN,
        end: -5.0,
        bottom: f32::INFINITY,
        start: 1e30,
    });
    let frame = p.app.frame(0).expect("frame");
    for q in testing::instances(&frame.scene).quads.iter() {
        assert!(q.bounds.iter().all(|v| v.is_finite()), "{:?}", q.bounds);
    }
}

#[test]
fn home_scrolls_in_landscape() {
    // 2400×1080 px is about 873×393 dp: the cards do not fit.
    let mut p = phone_with(painter(), H, W, Edges::ZERO);
    let first = p.settle();
    let (w, h) = (H as f32, W as f32);
    let offset = p.g.home_offset;
    assert_eq!(p.app.update(|| offset.get_untracked()), 0.0);
    let named = |p: &mut Phone, title: &str| {
        let tree = p.app.accessibility_tree();
        tree.nodes
            .iter()
            .any(|(_, n)| n.role() == accesskit::Role::ListItem && n.label() == Some(title))
    };
    assert!(!named(&mut p, "List"), "the Pages rows are below the fold");
    assert!(
        quads(&first, default_theme(false).colors.primary).len() == 1,
        "Add one shows"
    );

    // A slow drag up scrolls the content with the finger.
    p.drag((w / 2.0, h * 0.7), (w / 2.0, h * 0.3), 20, 30);
    p.settle();
    let dragged = p.app.update(|| offset.get_untracked());
    assert!(dragged > 100.0, "offset {dragged}");

    // At the end of the range, the last Pages row shows and opens its page.
    p.app.update(|| offset.set(1e6));
    let end = p.settle();
    let max = p.app.update(|| offset.get_untracked());
    assert!(
        max > dragged && max < 2_000.0,
        "clamped to the range: {max}"
    );
    for b in &visible_parts(&end)[1..] {
        assert!(inside(*b, 0.0, 0.0, w, h), "{b:?}");
    }
    let lab = node_box(&mut p, accesskit::Role::ListItem, "Lab");
    assert!(lab[1] + lab[3] <= h, "the row shows whole: {lab:?}");
    p.tap(lab);
    p.settle();
    assert_eq!(p.depth(), 2, "the Lab row opens the Lab page");
}

#[test]
fn navigate_to_each_page_and_back() {
    let mut p = phone();
    let bottom = H as f32 - SAFE.bottom * SCALE;
    for page in 0..Page::ALL.len() {
        let scene = p.open(page);
        assert_eq!(p.depth(), 2, "page {page} pushed");
        assert!(p.app.can_go_back());
        // The page ends above the gesture handle, and has no line of its own below its content.
        let low = lowest_glyph(&scene);
        assert!(low <= bottom, "page {page}: text at {low}");
        // The top bar's Back button, found by its name: every page's bar is the widget bar.
        let back = node_box(&mut p, accesskit::Role::Button, "Back");
        assert!(back[1] < SAFE.top * SCALE + 80.0 * SCALE, "{back:?}");
        p.tap(back);
        p.settle();
        assert_eq!(p.depth(), 1, "page {page} popped by its Back button");

        p.open(page);
        assert_eq!(p.depth(), 2);
        assert!(p.app.back(BackEvent::Invoked), "a system back pops it");
        let home = p.settle();
        assert_eq!(p.depth(), 1);
        assert!(!p.app.can_go_back());
        assert!(!p.app.back(BackEvent::Invoked), "the platform's turn");
        // Home's one Tonal button, Reset, is back on screen.
        assert_eq!(tonal(&home, false).len(), 1, "home shows again");
    }
}

#[test]
fn text_page_uses_fallback_fonts() {
    let (painter, reads) = fallback_painter();
    let mut p = phone_with(painter, W, H, SAFE);
    p.settle();
    let cjk = "NotoSansCJK-Regular.ttc";
    let read = |name: &str| reads.lock().expect("log").iter().any(|f| f == name);
    assert!(read("Roboto-Regular.ttf"), "the primary font");
    assert!(!read(cjk), "the home screen is Latin only");

    let scene = p.open(Page::Text.index());
    assert!(read(cjk), "Japanese text reads the CJK font");
    assert!(read("NotoColorEmoji.ttf"), "emoji read the emoji font");
    assert!(testing::instances(&scene).glyphs.len() > 150);
    // Scrolling to the end of the page shows the color emoji line, and nothing panics.
    let x = W as f32 / 2.0;
    p.drag((x, H as f32 * 0.8), (x, H as f32 * 0.2), 10, 30);
    p.settle();
}

#[test]
fn text_page_draws_color_emoji_with_colrv1_fixture() {
    let mut p = phone_with(colrv1_painter(), W, H, SAFE);
    p.settle();
    p.open(Page::Text.index());
    // The host reports "yes" once a color glyph is drawn.
    p.app.set_color_emoji(true);
    // Scroll until the emoji card is on screen: 8 faces and hands, the family, the keycap.
    let x = W as f32 / 2.0;
    p.drag((x, H as f32 * 0.8), (x, H as f32 * 0.3), 10, 30);
    let scene = p.settle();
    let colored = testing::instances(&scene).color_glyphs.len();
    assert!(
        colored >= 10,
        "every emoji cluster is a color glyph: {colored}"
    );
    assert!(
        !p.app.text_painter_mut().emoji_without_color(),
        "nothing is blank"
    );
}

#[test]
fn color_emoji_line_follows_the_host() {
    assert_eq!(color_line(None), "color emoji: not drawn yet");
    assert_eq!(color_line(Some(true)), "color emoji: yes");
    assert_eq!(
        color_line(Some(false)),
        "color emoji: no — an emoji could not be drawn"
    );
    let mut p = phone();
    // The line is on the Text page.
    p.open(Page::Text.index());
    p.app.set_color_emoji(true);
    assert!(p.frame().is_some(), "the line repaints");
    p.app.set_color_emoji(true);
    assert!(p.frame().is_none(), "the same value changes nothing");
}

#[test]
fn gestures_page_card_springs_back() {
    let mut p = phone();
    let scene = p.open(Page::Gestures.index());
    let surface = default_theme(false).colors.surface;
    // The drag card is the last card on the page.
    let card = *page_quads(&scene, surface).last().expect("the drag card");
    let (cx, cy) = (card[0] + card[2] / 2.0, card[1] + card[3] / 2.0);
    p.touch(PointerPhase::Down, cx, cy, 1);
    for i in 1..=10 {
        let d = i as f32 * 20.0 * SCALE;
        p.touch(PointerPhase::Move, cx - d / 2.0, cy - d, 16);
    }
    let held = p.frame().expect("the card follows the finger");
    let moved = *page_quads(&held, surface).last().expect("the drag card");
    // It follows the finger from where the pan claimed it (the first move, 10 dp left and 20
    // dp up), without jumping by the slop.
    assert!(
        (moved[0] - (card[0] - 90.0 * SCALE)).abs() < 1.0
            && (moved[1] - (card[1] - 180.0 * SCALE)).abs() < 1.0,
        "{moved:?} {card:?}"
    );
    p.touch(PointerPhase::Up, cx - 100.0 * SCALE, cy - 200.0 * SCALE, 16);
    let rest = p.settle();
    let back = *page_quads(&rest, surface).last().expect("the drag card");
    assert!(
        (back[0] - card[0]).abs() < 0.5 && (back[1] - card[1]).abs() < 0.5,
        "springs back to its origin: {back:?} {card:?}"
    );
}

#[test]
fn motion_page_toggles_without_panicking() {
    let mut p = phone();
    let scene = p.open(Page::Motion.index());
    let primary = default_theme(false).colors.primary;
    let boxes = quads(&scene, primary);
    // Three spring boxes, four tween dots, and the two Filled buttons.
    assert_eq!(boxes.len(), 9, "{boxes:?}");
    let springs = &boxes[..3];
    let toggle = boxes[3];
    p.tap(toggle);
    p.frame();
    p.frame();
    let moving = p.frame().expect("the boxes move");
    let now = quads(&moving, primary);
    assert!(now[0][1] > springs[0][1], "SNAPPY moves down");
    let done = p.settle();
    let end = quads(&done, primary);
    for i in 0..3 {
        assert!(
            (end[i][1] - springs[i][1] - 100.0 * SCALE).abs() < 0.5,
            "box {i} settles 100 dp down: {:?} {:?}",
            end[i],
            springs[i]
        );
    }
}

/// The Drawing page's index among the home screen's page buttons.
const DRAWING: usize = 7;

/// The chart's line: its segments' end points, in px, in order.
fn chart_line(scene: &Scene) -> Vec<[f32; 4]> {
    let primary = to_linear_premul(default_theme(false).colors.primary);
    testing::instances(scene)
        .lines
        .iter()
        // The dots on it are zero-length lines.
        .filter(|l| l.color == primary && (l.points[0], l.points[1]) != (l.points[2], l.points[3]))
        .map(|l| l.points)
        .collect()
}

#[test]
fn drawing_page_draws_its_chart_and_shapes() {
    let mut p = phone();
    let scene = p.open(DRAWING);
    let (w, bottom) = (W as f32, H as f32 - SAFE.bottom * SCALE);
    for b in &page_parts(&scene)[1..] {
        assert!(inside(*b, 0.0, SAFE.top * SCALE, w, bottom), "{b:?}");
    }
    let inst = testing::instances(&scene);
    let points = drawing::POINTS;
    let line = chart_line(&scene);
    assert_eq!(
        line.len(),
        points - 1,
        "one segment between each two points"
    );
    // Five grid lines, a dot on each point, the line, and the clipped tile's cut edge.
    assert_eq!(inst.lines.len(), 5 + points + (points - 1) + 1);
    // The values, from the top of the plot (1.0) down: the segments follow the series.
    let values = drawing::series(1);
    let ys: Vec<f32> = line.iter().map(|l| l[1]).collect();
    for i in 1..points - 1 {
        let (dy, dv) = (ys[i] - ys[i - 1], values[i] - values[i - 1]);
        assert!(dy * dv <= 0.0, "a higher value is drawn higher: {i}");
    }
    // The shadowed tile's shadow, and the four tiles' names under them.
    assert!(!inst.shadows.is_empty());
    assert!(inst.glyphs.len() > 40, "{} glyphs", inst.glyphs.len());
}

/// Maintainer's phone (P2 Task 6, fix round 3): the chart's last dot sat on the plot's right
/// edge, cut in half by the canvas clip. Every dot (a zero-length line in the primary colour)
/// lies whole inside its clip, for each of six data sets. (No data set reaches 0 or 1; the
/// next test checks the plot's insets for those.)
#[test]
fn drawing_page_draws_every_chart_dot_whole() {
    let mut p = phone();
    let scene = p.open(DRAWING);
    let new_data = tonal(&scene, false)[0];
    let primary = to_linear_premul(default_theme(false).colors.primary);
    for seed in 1..=6 {
        let scene = if seed == 1 {
            p.settle()
        } else {
            p.tap(new_data);
            p.settle()
        };
        let dots: Vec<_> = testing::instances(&scene)
            .lines
            .iter()
            .filter(|l| l.color == primary && l.points[..2] == l.points[2..])
            .copied()
            .collect();
        assert_eq!(dots.len(), drawing::POINTS, "data set {seed}");
        for d in dots {
            let (x, y, r) = (d.points[0], d.points[1], d.half_width);
            let [cx, cy, cw, ch] = d.clip;
            assert!(
                x - r >= cx && x + r <= cx + cw && y - r >= cy && y + r <= cy + ch,
                "data set {seed}: dot at ({x}, {y}) r {r} outside its clip {:?}",
                d.clip
            );
        }
    }
}

/// Fix round 4: a dot at any edge of the plot (a value of 1.0 at its top, 0.0 at its bottom,
/// the last point at its right) lies whole inside the canvas, at small and large label sizes
/// (font scales 0.5 to 3) and on narrow and wide canvases.
#[test]
fn the_chart_plot_leaves_room_for_a_whole_dot_at_every_edge() {
    let r = drawing::DOT / 2.0;
    for (w, h) in [(200.0, 160.0), (360.0, 160.0), (900.0, 160.0)] {
        for line_h in [7.8, 15.6, 46.8] {
            let [x, y, pw, ph] = drawing::plot((w, h), 3.0 * line_h, line_h);
            // Value 1.0 at the top, 0.0 at the bottom, the last point at the right edge.
            assert!(y - r >= 0.0, "top: {w}×{h}, line {line_h}");
            assert!(y + ph + r <= h, "bottom: {w}×{h}, line {line_h}");
            assert!(x + pw + r <= w, "right: {w}×{h}, line {line_h}");
            assert!(
                pw > 0.0 && ph > 0.0,
                "a plot to draw: {w}×{h}, line {line_h}"
            );
        }
    }
}

#[test]
fn drawing_page_data_repaints_chart_without_layout() {
    let mut p = phone();
    let scene = p.open(DRAWING);
    let before = chart_line(&scene);
    // New data, the page's one Tonal button (the bar's Back is an icon button).
    let new_data = tonal(&scene, false)[0];
    let layouts = AppCounts::of(&p.app).layout_passes;
    p.tap(new_data);
    let after = p.settle();
    let now = chart_line(&after);
    assert_eq!(now.len(), before.len());
    assert_ne!(now, before, "the chart shows the new data");
    // The line moved up and down only: the points stay where the plot puts them across.
    for (a, b) in now.iter().zip(&before) {
        assert_eq!((a[0], a[2]), (b[0], b[2]));
    }
    assert_eq!(
        AppCounts::of(&p.app).layout_passes,
        layouts,
        "a repaint, never a relayout"
    );
}

#[test]
#[should_panic(expected = "never went idle")]
fn settle_fails_when_the_app_never_goes_idle() {
    let mut p = phone();
    p.settle();
    // A ticker that never stops keeps asking for frames.
    p.app.update(|| framebind_core::ticker(|_| true).start());
    p.settle();
}

#[test]
fn gestures_page_cards_keep_their_height_in_landscape() {
    let mut portrait = phone();
    let tall = card_quads(&portrait.open(Page::Gestures.index()));
    // 2400×1080 px is about 873×393 dp: the three cards do not fit, so the page scrolls
    // instead of squeezing them over each other.
    let mut p = phone_with(painter(), H, W, SAFE);
    let wide = card_quads(&p.open(Page::Gestures.index()));
    assert_eq!(tall.len(), 3, "{tall:?}");
    assert!(wide.len() >= 2, "{wide:?}");
    for (i, (w, t)) in wide.iter().zip(&tall).enumerate() {
        assert!((w[3] - t[3]).abs() < 0.5, "card {i}: {w:?} vs {t:?}");
    }
    for pair in wide.windows(2) {
        assert!(pair[0][1] + pair[0][3] <= pair[1][1] + 0.5, "{pair:?}");
    }
    // A long slow drag up on the first card scrolls the page to its end: the drag card, at
    // its full height, above the gesture handle.
    let first = wide[0];
    let x = first[0] + first[2] / 2.0;
    let from = first[1] + first[3] / 2.0;
    p.drag((x, from), (x, from - 600.0 * SCALE), 30, 30);
    let end = card_quads(&p.settle());
    let drag_card = *end.last().expect("the drag card");
    assert!(
        (drag_card[3] - tall[2][3]).abs() < 0.5,
        "{drag_card:?} vs {:?}",
        tall[2]
    );
    assert!(
        drag_card[1] + drag_card[3] <= W as f32 - SAFE.bottom * SCALE,
        "on screen: {drag_card:?}"
    );
}

#[test]
fn release_velocity_is_capped() {
    use crate::gestures::release_velocity;
    let fling = FlingConfig::default();
    assert_eq!(fling.max_speed, 8_000.0, "the default cap these cases read");
    assert_eq!(
        release_velocity(1_000.0, -2_000.0, fling),
        (1_000.0, -2_000.0)
    );
    assert_eq!(release_velocity(1e6, 0.0, fling), (8_000.0, 0.0));
    // The direction is kept: 6000 × 8000 is 10 000 dp/s.
    let (vx, vy) = release_velocity(-6_000.0, 8_000.0, fling);
    assert!(
        (vx + 4_800.0).abs() < 0.01 && (vy - 6_400.0).abs() < 0.01,
        "{vx} {vy}"
    );
    assert_eq!(release_velocity(f32::NAN, 5.0, fling), (0.0, 5.0));
    assert_eq!(
        release_velocity(f32::INFINITY, f32::MAX, fling),
        (0.0, 8_000.0)
    );
    // The host's cap, and the default's in place of one that is not usable.
    let cap = |max| FlingConfig::new(FlingCurve::Spline, 20.0, max);
    assert_eq!(release_velocity(1e6, 0.0, cap(500.0)), (500.0, 0.0));
    assert_eq!(release_velocity(0.0, -1e6, cap(f32::NAN)), (0.0, -8_000.0));
    assert_eq!(release_velocity(1e6, 0.0, cap(0.0)), (8_000.0, 0.0), "zero");
    // `cap` sets `min_speed` to 20: a cap of 10 is below it, so the limits are out of order.
    assert_eq!(
        release_velocity(1e6, 0.0, cap(10.0)),
        (8_000.0, 0.0),
        "below min"
    );
}

/// The drag card springs back from its release speed capped at the host's fling speed
/// (`Env::fling`'s `max_speed`), as a scroll view's and a swipe row's releases are: the same
/// fast flick carries it less far under a lower cap.
#[test]
fn the_drag_cards_release_is_capped_at_the_hosts_fling_speed() {
    let flick = |max_speed: f32| -> f32 {
        let mut p = phone();
        p.app
            .set_fling_config(FlingConfig::new(FlingCurve::Spline, 20.0, max_speed));
        let scene = p.open(Page::Gestures.index());
        let surface = default_theme(false).colors.surface;
        let card = *page_quads(&scene, surface).last().expect("the drag card");
        let (cx, cy) = (card[0] + card[2] / 2.0, card[1] + card[3] / 2.0);
        // Up and left at 5,000 dp/s: 40 dp every 8 ms.
        p.touch(PointerPhase::Down, cx, cy, 1);
        for i in 1..=10 {
            let d = i as f32 * 40.0 * SCALE;
            p.touch(PointerPhase::Move, cx - d / 2.0, cy - d, 8);
        }
        let d = 400.0 * SCALE;
        p.touch(PointerPhase::Up, cx - d / 2.0, cy - d, 8);
        let mut after = None;
        for _ in 0..3 {
            after = p.frame().or(after);
        }
        let at = *page_quads(&after.expect("the card moves"), surface)
            .last()
            .expect("the drag card");
        // How far above its place the card is, in dp.
        (card[1] - at[1]) / SCALE
    };
    let (low, high) = (flick(500.0), flick(8_000.0));
    assert!(
        high > low + 10.0,
        "a 500 dp/s cap carries the card less far than 8,000 dp/s: {low} dp against {high} dp"
    );
}

/// Maintainer's phone (2026-11-11): the Back button sat 8 dp from the edge while the cards
/// below it sit 16 dp in. The bar's Back is an icon button: its box starts where the cards do,
/// and its arrow sits further in.
#[test]
fn back_button_lines_up_with_the_cards() {
    let mut p = phone();
    let page = p.open(Page::Gestures.index()); // Gestures: cards below the top bar
    let back = node_box(&mut p, accesskit::Role::Button, "Back");
    let card_left = page_quads(&page, default_theme(false).colors.surface)
        .iter()
        .map(|b| b[0])
        .fold(f32::MAX, f32::min);
    assert!(
        (back[0] - card_left).abs() < 0.5,
        "Back at {} px, cards at {} px",
        back[0],
        card_left
    );
}

// ---- the Fields page ----

/// Whether a quad with a border is a text field's box: its border is the field border, the
/// focus border or the error border, in either theme. A card has a `Separator` line and a Tonal
/// button an `Outline` hairline.
fn is_field_box(q: &framebind_render::instances::QuadInstance) -> bool {
    [false, true].into_iter().any(|dark| {
        let c = default_theme(dark).colors;
        [c.field_border, c.primary, c.danger]
            .into_iter()
            .any(|role| q.border == to_linear_premul(role))
    }) && q.border_width > 0.0
}

/// The field boxes that show, `[x, y, w, h]` px in paint order: of Name, Email, Password,
/// Note, Code and Nickname, those on screen. They are the quads on the page with a field's
/// border.
fn field_boxes(scene: &Scene) -> Vec<[f32; 4]> {
    testing::instances(scene)
        .quads
        .iter()
        .filter(|q| is_field_box(q))
        .filter_map(|q| visible(q.bounds, q.clip))
        .collect()
}

mod desktop_page;
mod dialog_motion;
mod dim;
mod drawing_page;
mod feed_fling;
mod fields_page;
mod glass_pages;
mod gpu_energy;
mod home_glass;
mod home_glass_control;
mod home_page;
mod images_page;
mod lab_page;
mod list_data;
mod list_glass;
mod list_page;
mod lists_page;
mod motion_page;
mod root;
mod scene_set;
mod sidebar_form;
/// The test steps the test files share; `control_states`' tests use its `theme_probe`.
pub(crate) mod support;
mod tab_form;

/// The gallery as accessibility services see it: the tree a platform adapter is given.
mod accessibility;
