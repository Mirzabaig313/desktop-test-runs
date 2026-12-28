//! The navigator's dim, drawn in four forms that have to look the same:
//!
//! - A: a translucent black shield over the page, `Rgba(0, 0, 0, round(dim × 255))`.
//! - B: a copy of the navigator's structure with the page at `Visual::darken(dim)`.
//! - C: the real navigator, which darkens its page.
//! - D: the real navigator with `navigator_with_blended_dim`, which must equal A in every pixel.
//!
//! A channel of B or C may differ from A by at most 2, and the sampled flat points must be equal. B
//! must equal C, or the copy no longer matches the navigator.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;

use framebind_core::{
    App, BuildCx, Dimension, ElementId, LayoutStyle, Offsets, Position, Rgba, Scene, Transform,
    View, Visual, signal,
};
use framebind_render::geometry::Size;
use framebind_render::testing::reference::{
    Image, OpaqueOrdering, ReferenceAtlases, compare_rgba, render_clamped, render_ordered,
};
use framebind_widgets::{ColorRole, column, default_theme};

use super::{Shown, THEMES, painter, theme_name};
use crate::scene_set::feed;
use crate::scene_set::text_page;
use crate::scene_set::{Config, Controls, SAFE_AREA, SceneId};

/// In levels of 255.
const MAX_CHANNEL_DELTA: u8 = 2;
/// The renderer's three ways to draw a frame, as a failure names them.
const ROUTINGS: [&str; 3] = ["depth", "runs", "clamped"];
/// A sample of the background, in dp below the top of the screen, inside the page's top padding.
const BACKGROUND_Y_DP: f32 = 52.0;
/// A sample inside a card, between its top edge (64 dp) and its title (80 dp).
const CARD_Y_DP: f32 = 72.0;
/// The x of the samples on the page below, in the strip that shows left of the incoming screen.
const BELOW_X_PX: u32 = 24;
/// How far the incoming page's sample is from the right edge.
const INCOMING_INSET_PX: u32 = 3;
/// How far around a sample the colour has to be the same.
const NEIGHBOUR_PX: u32 = 2;

/// Where the navigator puts both screens in a frame, read from its own frames.
#[derive(Clone, Copy)]
struct Pose {
    frame: &'static str,
    /// In dp.
    below_x: f32,
    /// In dp.
    above_x: f32,
    /// The alpha of the black over the screen below.
    dim: f32,
}

const fn frame_pose(frame: &'static str, below_x: f32, above_x: f32, dim: f32) -> Pose {
    Pose {
        frame,
        below_x,
        above_x,
        dim,
    }
}

const POCO_POSES: [Pose; 4] = [
    frame_pose("slide frame 3", -21.547_024, 303.965_73, 0.066_272_4),
    frame_pose("slide frame 6", -63.068_054, 137.881_62, 0.193_979_04),
    frame_pose("slide frame 9", -84.566_57, 51.887_56, 0.260_102_24),
    frame_pose("back held half way", -93.636_92, 15.606_153_5, 0.288_000_02),
];

const PIXEL_6_POSES: [Pose; 4] = [
    frame_pose("slide frame 3", -22.721_964, 320.540_7, 0.066_272_4),
    frame_pose("slide frame 6", -66.507_095, 145.400_18, 0.193_979_04),
    frame_pose("slide frame 9", -89.177_9, 54.716_938, 0.260_102_24),
    frame_pose("back held half way", -98.742_85, 16.457_142, 0.288_000_02),
];

fn poses(config: Config) -> &'static [Pose; 4] {
    if config == Config::POCO {
        &POCO_POSES
    } else {
        &PIXEL_6_POSES
    }
}

/// How the copied structure dims the page below. Form C has no value here.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    /// Form A: a black shield over the page.
    Shield,
    /// Form B: the page at `Visual::darken(dim)`.
    Darken,
}

/// A screen as the navigator builds it: a slot at `x` with a page that holds the content and the
/// shield.
fn screen(cx: &mut BuildCx, content: impl View, x: f32, dim: f32, form: Form) -> ElementId {
    let slot = cx.element();
    let page = cx.element();
    let content = content.build(cx);
    let shield = cx.element();
    cx.set_children(page, &[content, shield]);
    cx.set_children(slot, &[page]);
    for e in [slot, page, shield] {
        cx.bind_layout(e, fill_parent);
    }
    let dark = cx.env().dark;
    cx.bind_visual(page, move || {
        let page = Visual::default().background(default_theme(dark.get()).colors.background);
        match form {
            Form::Shield => page,
            Form::Darken => page.darken(dim),
        }
    });
    cx.bind_transform(slot, move || Transform::translate(x, 0.0));
    cx.bind_visual(shield, move || {
        let alpha = (dim * 255.0).round().clamp(0.0, 255.0) as u8;
        let black = (form == Form::Shield && alpha > 0).then_some(Rgba(0, 0, 0, alpha));
        Visual::default().background(black)
    });
    slot
}

fn fill_parent() -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(0.0),
            end: Some(0.0),
            bottom: Some(0.0),
            start: Some(0.0),
        },
        ..LayoutStyle::default()
    }
}

/// The feed below and the text page above, placed by `pose`.
fn screens(pose: Pose, form: Form) -> impl View {
    let (below_x, above_x, dim) = (pose.below_x, pose.above_x, pose.dim);
    move |cx: &mut BuildCx| {
        let container = cx.element();
        cx.bind_layout(container, || LayoutStyle {
            grow: 1.0,
            shrink: 1.0,
            basis: Dimension::Dp(0.0),
            ..LayoutStyle::default()
        });
        let dark = cx.env().dark;
        cx.bind_visual(container, move || {
            Visual::default()
                .background(default_theme(dark.get()).colors.background)
                .clip(true)
        });
        let below = screen(cx, feed::page(signal(0.0), false), below_x, dim, form);
        let above = screen(cx, text_page::page(signal(0.0)), above_x, 0.0, form);
        cx.set_children(container, &[below, above]);
        container
    }
}

fn root(pose: Pose, form: Form) -> Box<dyn View> {
    Box::new(
        column((screens(pose, form),))
            .grow(1.0)
            .safe_area()
            .background(ColorRole::Background),
    )
}

/// The set-up of `Shown::new` for a scene of this test's own.
fn shown_with(config: Config, dark: bool, form: Form, pose: &Pose) -> Shown {
    let slot = Rc::new(Cell::new(None));
    let put = Rc::clone(&slot);
    let pose = *pose;
    let mut app = App::new(painter(), move || {
        put.set(Some(Controls::new()));
        root(pose, form)
    });
    app.set_viewport(config.width_px, config.height_px, config.scale);
    app.set_safe_area(SAFE_AREA);
    app.set_system_dark(dark);
    Shown {
        app,
        controls: slot.get().expect("App::new builds the scene"),
        now: 0,
        scale: config.scale,
        surface: Size {
            w: config.width_px,
            h: config.height_px,
        },
        atlases: ReferenceAtlases::new(),
        clear: Rgba(0, 0, 0, 255),
        first_frame_ns: None,
    }
}

/// In the order of [`ROUTINGS`].
fn through_routings(shown: &mut Shown, scene: &Scene) -> [Image; 3] {
    shown.apply_uploads();
    let drawn = |ordering| {
        render_ordered(scene, shown.clear, shown.surface, &shown.atlases, ordering).image
    };
    let depth = drawn(OpaqueOrdering::Depth);
    let runs = drawn(OpaqueOrdering::Runs);
    let clamped = render_clamped(scene, shown.clear, shown.surface, &shown.atlases).image;
    [depth, runs, clamped]
}

fn drawn(config: Config, dark: bool, form: Form, pose: &Pose) -> [Image; 3] {
    let mut shown = shown_with(config, dark, form, pose);
    let scene = shown.settle();
    through_routings(&mut shown, &scene)
}

struct Comparison {
    /// Frame, routing, configuration and theme, for a failure message.
    key: String,
    differing_pixels: u64,
    max_channel_delta: u8,
}

fn compare(key: String, a: &Image, b: &Image) -> Comparison {
    let difference = compare_rgba(&a.pixels, &b.pixels, a.width);
    Comparison {
        key,
        differing_pixels: difference.differing_pixels,
        max_channel_delta: difference.max_channel_delta,
    }
}

/// The background of the page below, a card on it, and the background of the incoming page.
fn sample_points(config: Config) -> [(&'static str, u32, u32); 3] {
    let px = |dp: f32| (dp * config.scale).round() as u32;
    [
        ("below background", BELOW_X_PX, px(BACKGROUND_Y_DP)),
        ("card interior", BELOW_X_PX, px(CARD_Y_DP)),
        (
            "incoming background",
            config.width_px - INCOMING_INSET_PX,
            px(BACKGROUND_Y_DP),
        ),
    ]
}

fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let at = 4 * (y as usize * image.width as usize + x as usize);
    [
        image.pixels[at],
        image.pixels[at + 1],
        image.pixels[at + 2],
        image.pixels[at + 3],
    ]
}

/// A sampled point in the three forms.
struct FlatSample {
    key: String,
    shield: [u8; 4],
    darken: [u8; 4],
    navigator: [u8; 4],
}

/// Whether the pixels [`NEIGHBOUR_PX`] away have the same colour. On an edge or in text, an equal
/// sample would prove nothing.
fn is_flat(image: &Image, x: u32, y: u32) -> bool {
    let centre = pixel(image, x, y);
    [
        (x - NEIGHBOUR_PX, y),
        (x + NEIGHBOUR_PX, y),
        (x, y - NEIGHBOUR_PX),
        (x, y + NEIGHBOUR_PX),
    ]
    .iter()
    .all(|&(nx, ny)| pixel(image, nx, ny) == centre)
}

struct FrameReport {
    /// Form B against form A.
    comparisons: Vec<Comparison>,
    /// Form C against form A.
    navigator: Vec<Comparison>,
    /// Form B against form C.
    copy: Vec<Comparison>,
    /// Form D against form A.
    blended: Vec<Comparison>,
    samples: Vec<FlatSample>,
    /// The points that are not flat, or whose colours do not differ.
    bad_points: Vec<String>,
}

fn measure_frame(
    config: Config,
    dark: bool,
    pose: &Pose,
    navigator: &[Image; 3],
    blended: &[Image; 3],
) -> FrameReport {
    let tag = format!("{} | {} | {}", pose.frame, config.name, theme_name(dark));
    let shield = drawn(config, dark, Form::Shield, pose);
    let darken = drawn(config, dark, Form::Darken, pose);
    let mut report = FrameReport {
        comparisons: Vec::new(),
        navigator: Vec::new(),
        copy: Vec::new(),
        blended: Vec::new(),
        samples: Vec::new(),
        bad_points: Vec::new(),
    };
    let points = sample_points(config);
    for (i, routing) in ROUTINGS.iter().enumerate() {
        let key = format!("{tag} | {routing}");
        report
            .comparisons
            .push(compare(key.clone(), &shield[i], &darken[i]));
        report
            .navigator
            .push(compare(key.clone(), &shield[i], &navigator[i]));
        report
            .copy
            .push(compare(key.clone(), &darken[i], &navigator[i]));
        report
            .blended
            .push(compare(key.clone(), &shield[i], &blended[i]));
        for (name, x, y) in points {
            report.samples.push(FlatSample {
                key: format!("{key} | {name}"),
                shield: pixel(&shield[i], x, y),
                darken: pixel(&darken[i], x, y),
                navigator: pixel(&navigator[i], x, y),
            });
        }
    }
    let colours = points.map(|(_, x, y)| pixel(&shield[2], x, y));
    for (n, (name, x, y)) in points.iter().enumerate() {
        let alone = colours
            .iter()
            .enumerate()
            .all(|(m, colour)| m == n || *colour != colours[n]);
        if !is_flat(&shield[2], *x, *y) || !alone {
            report.bad_points.push(format!("{tag} | {name}"));
        }
    }
    report
}

/// S7's frames that the poses name, each through the three routings.
fn frames_named_by_the_poses(mut shown: Shown, config: Config) -> Vec<[Image; 3]> {
    let mut images = Vec::new();
    for frame in SceneId::Transition.frames() {
        let scene = shown.draw(frame);
        if poses(config).iter().any(|p| p.frame == frame.name) {
            images.push(through_routings(&mut shown, &scene));
        }
    }
    images
}

fn measure(config: Config, dark: bool) -> Vec<FrameReport> {
    let navigator =
        frames_named_by_the_poses(Shown::new(SceneId::Transition, config, dark), config);
    let blended = frames_named_by_the_poses(Shown::blended_transition(config, dark), config);
    poses(config)
        .iter()
        .zip(navigator.iter().zip(&blended))
        .map(|(pose, (image, blend))| measure_frame(config, dark, pose, image, blend))
        .collect()
}

/// Every dimmed frame, drawn once for all tests, with a thread for each configuration and theme.
fn reports() -> &'static [FrameReport] {
    static ALL: OnceLock<Vec<FrameReport>> = OnceLock::new();
    ALL.get_or_init(|| {
        let jobs: Vec<(Config, bool)> = Config::ALL
            .into_iter()
            .flat_map(|config| THEMES.map(|(dark, _)| (config, dark)))
            .collect();
        std::thread::scope(|scope| {
            let handles: Vec<_> = jobs
                .iter()
                .map(|&(config, dark)| scope.spawn(move || measure(config, dark)))
                .collect();
            handles
                .into_iter()
                .flat_map(|handle| match handle.join() {
                    Ok(frames) => frames,
                    Err(panic) => std::panic::resume_unwind(panic),
                })
                .collect()
        })
    })
}

/// 4 frames, 2 configurations, 2 themes and 3 routings.
const COMPARISONS: usize = 4 * 2 * 2 * 3;

fn record(all: &[&Comparison]) -> String {
    let lines: Vec<String> = all
        .iter()
        .map(|c| {
            format!(
                "{} | differing_pixels={} max_channel_delta={}",
                c.key, c.differing_pixels, c.max_channel_delta
            )
        })
        .collect();
    lines.join("\n")
}

/// A line for each comparison that differs too much.
fn over_the_criterion(all: &[&Comparison]) -> Vec<String> {
    all.iter()
        .filter(|c| c.max_channel_delta > MAX_CHANNEL_DELTA)
        .map(|c| {
            format!(
                "{}: max delta {} over {} pixels",
                c.key, c.max_channel_delta, c.differing_pixels
            )
        })
        .collect()
}

#[test]
fn the_darkened_page_stays_within_two_levels() {
    let all: Vec<&Comparison> = reports().iter().flat_map(|r| &r.comparisons).collect();
    assert_eq!(all.len(), COMPARISONS);
    // For information. No bound holds these counts.
    eprintln!("dim gate, form B against A:\n{}", record(&all));
    let over = over_the_criterion(&all);
    assert!(over.is_empty(), "{}", over.join("\n"));
}

#[test]
fn the_navigators_dim_stays_within_two_levels() {
    let all: Vec<&Comparison> = reports().iter().flat_map(|r| &r.navigator).collect();
    assert_eq!(all.len(), COMPARISONS);
    eprintln!("dim gate, form C against A:\n{}", record(&all));
    let over = over_the_criterion(&all);
    assert!(over.is_empty(), "{}", over.join("\n"));
}

#[test]
fn flat_points_are_equal_bit_for_bit() {
    let samples: Vec<&FlatSample> = reports().iter().flat_map(|r| &r.samples).collect();
    // Three points for each comparison.
    assert_eq!(samples.len(), COMPARISONS * 3);
    let unequal: Vec<String> = samples
        .iter()
        .filter(|s| s.shield != s.darken || s.shield != s.navigator)
        .map(|s| {
            format!(
                "{}: shield {:?}, darken {:?}, navigator {:?}",
                s.key, s.shield, s.darken, s.navigator
            )
        })
        .collect();
    assert!(unequal.is_empty(), "{}", unequal.join("\n"));
}

#[test]
fn sampled_points_are_flat_and_distinct() {
    let bad: Vec<&String> = reports().iter().flat_map(|r| &r.bad_points).collect();
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn the_darken_copy_draws_the_navigators_frames() {
    let copies: Vec<&Comparison> = reports().iter().flat_map(|r| &r.copy).collect();
    assert_eq!(copies.len(), COMPARISONS);
    let differ: Vec<String> = copies
        .iter()
        .filter(|c| c.differing_pixels > 0)
        .map(|c| format!("{}: {} pixels differ", c.key, c.differing_pixels))
        .collect();
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}

#[test]
fn the_blended_navigator_draws_the_shield_form_exactly() {
    let blended: Vec<&Comparison> = reports().iter().flat_map(|r| &r.blended).collect();
    assert_eq!(blended.len(), COMPARISONS);
    let differ: Vec<String> = blended
        .iter()
        .filter(|c| c.differing_pixels > 0)
        .map(|c| format!("{}: {} pixels differ", c.key, c.differing_pixels))
        .collect();
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}
