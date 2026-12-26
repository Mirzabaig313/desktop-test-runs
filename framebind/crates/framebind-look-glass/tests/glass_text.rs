//! How much of a page's text the Glass look lets through, drawn by the CPU reference: under a large
//! Regular surface no more than Apple's glass does, and never more as the slider rises.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Density, Dimension, ElementId, GlassLevel, GlassMaterial, GlassStyle, LayoutStyle,
    Offsets, Position, Rgba, TextStyle, Visual,
};
use framebind_look_glass::GLASS;
use framebind_render::backend::TextureUpload;
use framebind_render::geometry::Size;
use framebind_render::scene::Scene;
use framebind_render::testing::reference::{Image, ReferenceAtlases, render, render_glass};
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{LookInput, Material};

const SCALE: f32 = 2.0;
/// The page's side, dp, and how far in the glass begins.
const PAGE_DP: f32 = 236.0;
const INSET_DP: f32 = 28.0;
const LINE_DP: f32 = 25.0;

fn placed(x: f32, y: f32, w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(y),
            ..Offsets::default()
        },
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

/// The page's ground and its text's colour: those of the page Apple's glass was captured over.
fn colors(dark: bool) -> (Rgba, Rgba) {
    if dark {
        (Rgba(28, 28, 30, 255), Rgba(255, 255, 255, 255))
    } else {
        (Rgba(255, 255, 255, 255), Rgba(0, 0, 0, 255))
    }
}

/// A page of lines of 13 dp text 25 dp apart with a heading of 17 dp every fifth, as Apple's glass was
/// captured over, and a glass surface `height` dp tall over its middle.
fn page(dark: bool, height: f32, style: Option<GlassStyle>) -> (TestApp, Vec<TextureUpload>) {
    let side = (PAGE_DP * SCALE) as u32;
    let config = TestAppConfig {
        width_px: side,
        height_px: side,
        scale: SCALE,
        ..TestAppConfig::default()
    };
    let (_, ink) = colors(dark);
    let mut app = TestApp::from_config(config, move || {
        move |cx: &mut BuildCx| -> ElementId {
            let root = cx.element();
            let mut kids: Vec<ElementId> = (0..10)
                .map(|n| {
                    let px = if n % 5 == 1 { 17.0 } else { 13.0 };
                    let line = "Learn about the design, history and measurement".to_owned();
                    let e = cx.text(move || line.clone(), move || (TextStyle::new(px), ink));
                    cx.bind_layout(e, move || placed(4.0, LINE_DP * n as f32, 400.0, 20.0));
                    e
                })
                .collect();
            if let Some(style) = style {
                let glass = cx.element();
                let top = (PAGE_DP - height) / 2.0;
                let width = PAGE_DP - 2.0 * INSET_DP;
                cx.bind_layout(glass, move || placed(INSET_DP, top, width, height));
                cx.bind_visual(glass, move || {
                    let radius = (height / 2.0).min(34.0);
                    Visual::default().radii([radius; 4]).glass(style)
                });
                kids.push(glass);
            }
            cx.set_children(root, &kids);
            root
        }
    });
    app.settle();
    let uploads = app.app_mut().text_painter_mut().take_uploads();
    (app, uploads)
}

/// The page of `style`'s glass drawn by the CPU reference, or with `None` the page alone.
fn drawn(dark: bool, height: f32, style: Option<GlassStyle>) -> Image {
    let (app, uploads) = page(dark, height, style);
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&uploads);
    let side = (PAGE_DP * SCALE) as u32;
    let size = Size { w: side, h: side };
    let scene: &Scene = app.scene();
    let wanted = usize::from(style.is_some());
    assert_eq!(scene.cost(size).glass.surfaces, wanted, "drawn as glass");
    let (ground, _) = colors(dark);
    if style.is_some() {
        render_glass(scene, ground, size, &atlases)
    } else {
        render(scene, ground, size, &atlases).image
    }
}

/// The text's contrast in the middle of the page, `inset` dp inside a surface `height` dp tall: the
/// spread of the luma (0 to 255) once what is wider than letters (a Gaussian of 12 px) is taken out.
fn contrast(image: &Image, height: f32, inset: f32) -> f32 {
    let (left, top) = (INSET_DP + inset, (PAGE_DP - height) / 2.0 + inset);
    let px = |dp: f32| (dp * SCALE) as usize;
    let (x0, x1) = (px(left), px(PAGE_DP - left));
    let (y0, y1) = (px(top), px(PAGE_DP - top));
    let (w, h) = (x1 - x0, y1 - y0);
    let luma: Vec<f32> = (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .map(|(x, y)| {
            let [r, g, b, _] = image.pixel(x as u32, y as u32).map(f32::from);
            0.2126 * r + 0.7152 * g + 0.0722 * b
        })
        .collect();
    let across = blurred(&luma, w, h, 1, w);
    let wide = blurred(&across, w, h, w, h);
    let detail: Vec<f32> = luma.iter().zip(&wide).map(|(a, b)| a - b).collect();
    let mean = detail.iter().sum::<f32>() / detail.len() as f32;
    let square = detail.iter().map(|d| (d - mean) * (d - mean)).sum::<f32>();
    (square / detail.len() as f32).sqrt()
}

/// `luma` (`w` by `h`) blurred by a Gaussian of 12 px along the axis whose neighbours lie `step` apart,
/// `side` of them, the edge repeated.
fn blurred(luma: &[f32], w: usize, h: usize, step: usize, side: usize) -> Vec<f32> {
    const SIGMA: f32 = 12.0;
    let weights: Vec<f32> = (0..=36)
        .map(|d| (-(d * d) as f32 / (2.0 * SIGMA * SIGMA)).exp())
        .collect();
    let sum = 2.0 * weights.iter().sum::<f32>() - weights[0];
    (0..w * h)
        .map(|i| {
            let at = i / step % side;
            let first = i - at * step;
            let read = |to: usize| luma[first + to * step];
            let mut value = weights[0] * read(at);
            for (d, weight) in weights.iter().enumerate().skip(1) {
                value += weight * (read(at.saturating_sub(d)) + read((at + d).min(side - 1)));
            }
            value / sum
        })
        .collect()
}

/// The part of the text's contrast, in percent, that is left under glass of `material` at `slider` on a
/// surface `height` dp tall. The page alone is drawn once for each mode and height.
struct Shares {
    bare: Rc<RefCell<Vec<(bool, f32, f32)>>>,
}

impl Shares {
    fn new() -> Shares {
        Shares {
            bare: Rc::default(),
        }
    }

    fn of(&self, (dark, material): (bool, GlassMaterial), height: f32, slider: f32) -> f32 {
        // Clear of the rim's light, and of the lens on a large surface.
        let inset = if height > 100.0 { 34.0 } else { 10.0 };
        let known = self
            .bare
            .borrow()
            .iter()
            .find(|(d, h, _)| (*d, *h) == (dark, height))
            .map(|(_, _, bare)| *bare);
        let bare = known.unwrap_or_else(|| {
            let bare = contrast(&drawn(dark, height, None), height, inset);
            self.bare.borrow_mut().push((dark, height, bare));
            bare
        });
        let input = LookInput::new(dark, Density::Touch, false, false, false);
        let theme = GLASS.theme(input.with_glass_material(material));
        let Material::Glass(tokens) = theme.materials.bar else {
            panic!("a bar is glass in the Glass look");
        };
        let bar = tokens.at(GlassLevel::from_fraction(slider));
        let none = Rgba(0, 0, 0, 0);
        let style = GlassStyle::new(none, Rgba(255, 0, 255, 255)).with_model(bar.small, bar.large);
        100.0 * contrast(&drawn(dark, height, Some(style)), height, inset) / bare
    }
}

/// The percent of the text's contrast Apple's glass leaves under a surface 180 dp tall at the slider's
/// 0, 0.5 and 1, measured in captures of macOS 27.3 (the anchors between them were not captured: the
/// middle of the two beside them).
const APPLE_DARK: [f32; 5] = [5.5, 4.2, 2.9, 1.75, 0.6];
const APPLE_LIGHT: [f32; 5] = [3.1, 2.2, 1.3, 0.85, 0.4];

/// How many points of contrast more than Apple's our glass may leave. The text here is another font's;
/// the largest difference on it is 0.25 points.
const MARGIN: f32 = 0.5;

#[test]
fn large_glass_hides_text_as_apples_does() {
    let shares = Shares::new();
    let mut over = Vec::new();
    for (dark, apple) in [(true, APPLE_DARK), (false, APPLE_LIGHT)] {
        for (anchor, most) in apple.into_iter().enumerate() {
            let slider = 0.25 * anchor as f32;
            let left = shares.of((dark, GlassMaterial::Regular), 180.0, slider);
            println!("dark {dark} slider {slider}: {left:.2} % of the contrast, Apple's {most}");
            if left > most + MARGIN {
                over.push(format!("dark {dark} slider {slider}: {left:.2} for {most}"));
            }
        }
    }
    assert!(over.is_empty(), "{over:?}");
}

#[test]
fn the_slider_never_shows_more_text() {
    // Every tenth of the slider, under a control 44 dp tall and a card 180 dp tall. A fifth of a point
    // covers the rounding to 8 bits.
    let shares = Shares::new();
    let mut rises = Vec::new();
    for dark in [true, false] {
        for material in [GlassMaterial::Regular, GlassMaterial::Clear] {
            for height in [44.0, 180.0] {
                let left: Vec<f32> = (0..=10)
                    .map(|n| shares.of((dark, material), height, n as f32 / 10.0))
                    .collect();
                println!("dark {dark} {material:?} {height} dp: {left:.1?}");
                assert!(left[10] < left[0] - 1.0, "it falls: {left:?}");
                for n in 1..left.len() {
                    if left[n] > left[n - 1] + 0.2 {
                        rises.push(format!(
                            "dark {dark} {material:?} {height} dp at {n}: {left:.1?}"
                        ));
                    }
                }
            }
        }
    }
    assert!(rises.is_empty(), "{rises:#?}");
}
