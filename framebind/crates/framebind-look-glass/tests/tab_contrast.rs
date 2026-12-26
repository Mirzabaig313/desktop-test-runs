//! How well the tab bar's labels and icons read in the Glass look, on the CPU reference's pixels: at
//! every material and slider step, over flat colours and over a strip of colours, each fully covered
//! pixel of a label or an icon against the pixel drawn there without it.

use std::fmt::Write as _;

use framebind_core::{
    BuildCx, Density, Dimension, ElementId, Env, GlassLevel, GlassMaterial, LayoutStyle, Offsets,
    Position, Rgba, Signal, View, Visual, signal,
};
use framebind_look_glass::GLASS;
use framebind_render::geometry::Size;
use framebind_render::testing::reference::{Image, ReferenceAtlases, render, render_glass};
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{
    ColorRole, Look, LookInput, column, contrast_ratio, icons, set_look, spacer, tab_bar,
};

const SCALE: f32 = 2.0;
const WIDTH_DP: f32 = 402.0;
const HEIGHT_DP: f32 = 116.0;
/// The bar: 21 dp from the sides, 62 dp tall, 26 dp above the window's bottom edge.
const BAR_X_DP: f32 = 21.0;
const BAR_Y_DP: f32 = 28.0;
const BAR_HEIGHT_DP: f32 = 62.0;
const TABS: usize = 4;

/// WCAG 2.2's least contrast for an icon and for large text, which the bold labels are held to.
const LEAST: f32 = 3.0;

/// Glass with an app's own label colour in the dark theme: a grey that reads better on dark than on
/// light, though its luminance (0.36) is under the middle.
const GREY_IN_DARK: Look = GLASS.with_adjust(|input, mut theme| {
    if input.dark {
        theme.colors.on_surface = Rgba(161, 161, 170, 255);
    }
    theme
});

/// Glass with an app's own label colour in the light theme: a grey that a hover fill comes close to.
const GREY_IN_LIGHT: Look = GLASS.with_adjust(|input, mut theme| {
    if !input.dark {
        theme.colors.on_surface = Rgba(82, 82, 91, 255);
    }
    theme
});

/// The gallery's strip.
const BANDS: [ColorRole; 5] = [
    ColorRole::TileBlue,
    ColorRole::TileOrange,
    ColorRole::TilePurple,
    ColorRole::TileGreen,
    ColorRole::TileIndigo,
];

/// What lies under the bar: five bands side by side, a flat colour being five of one.
type Page = [Rgba; 5];

/// The flat colours (the ends of every channel, two greys and Apple's colours) and the strip, both
/// ways round.
fn pages(dark: bool) -> Vec<(String, Page)> {
    let colors = GLASS
        .theme(LookInput::new(dark, Density::Touch, false, false, false))
        .colors;
    let strip = BANDS.map(|role| colors.get(role));
    let mut flat: Vec<Rgba> = (0..8)
        .map(|n| {
            let end = |bit: u8| if n & bit == 0 { 0 } else { 255 };
            Rgba(end(1), end(2), end(4), 255)
        })
        .collect();
    flat.extend([
        Rgba(64, 64, 64, 255),
        Rgba(128, 128, 128, 255),
        colors.background,
        colors.surface,
        colors.danger,
    ]);
    flat.extend(strip);
    let mut pages: Vec<(String, Page)> = flat
        .into_iter()
        .map(|c| (format!("{},{},{}", c.0, c.1, c.2), [c; 5]))
        .collect();
    let mut turned = strip;
    turned.reverse();
    pages.extend([
        ("strip".to_owned(), strip),
        ("strip back".to_owned(), turned),
    ]);
    pages
}

/// The page of five bands, over the whole window.
fn bands(page: Signal<Page>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let root = cx.element();
        let kids: Vec<ElementId> = (0..5)
            .map(|n| {
                let band = cx.element();
                cx.bind_layout(band, move || LayoutStyle {
                    position: Position::Absolute,
                    inset: Offsets {
                        start: Some(WIDTH_DP / 5.0 * n as f32),
                        top: Some(0.0),
                        ..Offsets::default()
                    },
                    width: Dimension::Dp(WIDTH_DP / 5.0),
                    height: Dimension::Dp(HEIGHT_DP),
                    ..LayoutStyle::default()
                });
                cx.bind_visual(band, move || Visual::default().background(page.get()[n]));
                band
            })
            .collect();
        cx.set_children(root, &kids);
        cx.bind_layout(root, || LayoutStyle {
            position: Position::Absolute,
            ..LayoutStyle::default()
        });
        root
    }
}

/// The bar over a page, with its labels and icons or with none.
struct Bar {
    app: TestApp,
    env: Env,
    page: Signal<Page>,
    atlases: ReferenceAtlases,
}

impl Bar {
    fn new(look: Look, dark: bool, density: Density, inked: bool) -> Bar {
        let config = TestAppConfig {
            width_px: (WIDTH_DP * SCALE) as u32,
            height_px: (HEIGHT_DP * SCALE) as u32,
            scale: SCALE,
            ..TestAppConfig::default()
        };
        let made = std::rc::Rc::new(std::cell::Cell::new(None));
        let out = std::rc::Rc::clone(&made);
        let mut app = TestApp::from_config(config, move || {
            move |cx: &mut BuildCx| {
                let page = signal([Rgba(0, 0, 0, 255); 5]);
                out.set(Some((cx.env(), page)));
                let tabs = [
                    ("Home", icons::HOUSE),
                    ("Pages", icons::LAYOUT_GRID),
                    ("Fields", icons::TEXT_CURSOR_INPUT),
                    ("Lab", icons::FLASK_CONICAL),
                ];
                let bar = tabs
                    .into_iter()
                    .fold(tab_bar(signal(0)), |bar, (name, icon)| {
                        if inked {
                            bar.tab(name, |t| t.icon(icon))
                        } else {
                            bar.tab(" ", |t| t)
                        }
                    });
                column((bands(page), spacer(), bar)).build(cx)
            }
        });
        app.update(move || set_look(look));
        app.app_mut().set_density(density);
        app.app_mut().set_system_dark(dark);
        app.settle();
        let (env, page) = made.take().expect("built");
        Bar {
            app,
            env,
            page,
            atlases: ReferenceAtlases::new(),
        }
    }

    fn drawn(&mut self, page: Page, material: GlassMaterial, slider: f32) -> Image {
        let (env, shown) = (self.env, self.page);
        self.app.update(move || {
            shown.set(page);
            env.glass_material.set(material);
            env.glass_level_override
                .set(Some(GlassLevel::from_fraction(slider)));
        });
        self.app.settle();
        let uploads = self.app.app_mut().text_painter_mut().take_uploads();
        self.atlases.apply(&uploads);
        let size = Size {
            w: (WIDTH_DP * SCALE) as u32,
            h: (HEIGHT_DP * SCALE) as u32,
        };
        let scene = self.app.scene();
        let ground = Rgba(0, 0, 0, 255);
        if scene.cost(size).glass.surfaces > 0 {
            render_glass(scene, ground, size, &self.atlases)
        } else {
            render(scene, ground, size, &self.atlases).image
        }
    }
}

fn to_light(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// `ink` at full coverage over the opaque `under`, as the renderer blends it.
fn inked(ink: Rgba, under: [u8; 4]) -> [u8; 3] {
    let share = f32::from(ink.3) / 255.0;
    let mix = |top: u8, below: u8| {
        let light = to_light(top) * share + to_light(below) * (1.0 - share);
        let c = if light <= 0.003_130_8 {
            light * 12.92
        } else {
            1.055 * light.powf(1.0 / 2.4) - 0.055
        };
        (c * 255.0).round() as u8
    };
    [
        mix(ink.0, under[0]),
        mix(ink.1, under[1]),
        mix(ink.2, under[2]),
    ]
}

/// The least contrast of `ink`'s fully covered pixels in tab `index`: `with` is the bar's picture and
/// `without` the same with no label and no icon. A pixel where the ink cannot be told from what lies
/// under it counts, at the 1:1 it has.
fn least(with: &Image, without: &Image, index: usize, ink: Rgba) -> f32 {
    let px = |dp: f32| (dp * SCALE) as u32;
    let tab = (WIDTH_DP - 2.0 * BAR_X_DP) / TABS as f32;
    let left = BAR_X_DP + tab * index as f32;
    let (mut worst, mut covered) = (f32::INFINITY, 0);
    // Clear of the rim's light: the labels and icons lie 8 dp and more inside.
    for y in px(BAR_Y_DP + 8.0)..px(BAR_Y_DP + BAR_HEIGHT_DP - 8.0) {
        for x in px(left + 16.0)..px(left + tab - 16.0) {
            let (p, under) = (with.pixel(x, y), without.pixel(x, y));
            let want = inked(ink, under);
            if (0..3).all(|c| p[c].abs_diff(want[c]) <= 2) {
                covered += 1;
                let color = |c: [u8; 4]| Rgba(c[0], c[1], c[2], 255);
                worst = worst.min(contrast_ratio(color(p), color(under)));
            }
        }
    }
    assert!(covered >= 40, "tab {index}: {covered} covered pixels");
    worst
}

/// The least contrast of one material and step over every page: the chosen tab's and the others',
/// each with the page it was found on.
type Row = [(f32, String); 2];

fn row(bars: &mut [Bar; 2], inks: [Rgba; 2], dark: bool, at: (GlassMaterial, f32)) -> Row {
    let mut row: Row = [
        (f32::INFINITY, String::new()),
        (f32::INFINITY, String::new()),
    ];
    for (name, page) in pages(dark) {
        let [with, without] = [0, 1].map(|n: usize| bars[n].drawn(page, at.0, at.1));
        for index in 0..TABS {
            let kind = usize::from(index > 0);
            let found = least(&with, &without, index, inks[kind]);
            if found < row[kind].0 {
                row[kind] = (found, name.clone());
            }
        }
    }
    row
}

fn check(density: Density, dark: bool, setup: fn(&mut TestApp)) {
    check_look(GLASS, density, dark, setup);
}

fn check_look(look: Look, density: Density, dark: bool, setup: fn(&mut TestApp)) {
    let mut bars = [true, false].map(|inked| Bar::new(look, dark, density, inked));
    for bar in &mut bars {
        setup(&mut bar.app);
    }
    // An inactive window has labels of its own.
    let window_active = bars[0].env.window_active;
    let window_active = bars[0].app.update(move || window_active.get_untracked());
    let input = LookInput::new(dark, density, false, false, false);
    let colors = look.theme(input.with_window_active(window_active)).colors;
    let inks = [colors.primary, colors.on_surface];
    let (mut table, mut worst) = (String::new(), f32::INFINITY);
    for material in [
        GlassMaterial::Regular,
        GlassMaterial::Clear,
        GlassMaterial::Blur,
    ] {
        for slider in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let [chosen, others] = row(&mut bars, inks, dark, (material, slider));
            worst = worst.min(chosen.0).min(others.0);
            writeln!(
                table,
                "{density:?} dark {dark} {material:?} {slider}: chosen {:.2} on {}, others {:.2} on {}",
                chosen.0, chosen.1, others.0, others.1
            )
            .expect("a string");
        }
    }
    println!("{table}");
    assert!(worst >= LEAST, "{worst:.2} is under {LEAST}:1\n{table}");
}

#[test]
fn tabs_read_over_any_page_in_dark() {
    check(Density::Touch, true, |_| {});
}

#[test]
fn tabs_read_over_any_page_in_light() {
    check(Density::Touch, false, |_| {});
}

#[test]
fn compact_tabs_read_over_any_page_in_dark() {
    check(Density::Compact, true, |_| {});
}

#[test]
fn compact_tabs_read_over_any_page_in_light() {
    check(Density::Compact, false, |_| {});
}

#[test]
fn tabs_read_in_an_inactive_window() {
    for dark in [false, true] {
        check(Density::Compact, dark, |app| {
            app.app_mut().set_window_active(false);
        });
    }
}

#[test]
fn a_mid_grey_label_reads_in_dark() {
    for density in [Density::Touch, Density::Compact] {
        check_look(GREY_IN_DARK, density, true, |_| {});
    }
}

/// Puts a mouse pointer over the second tab.
fn hover_a_tab(app: &mut TestApp) {
    let tab = (WIDTH_DP - 2.0 * BAR_X_DP) / TABS as f32;
    app.hover(BAR_X_DP + tab * 1.5, BAR_Y_DP + BAR_HEIGHT_DP / 2.0);
}

#[test]
fn a_tab_under_the_pointer_reads() {
    for dark in [false, true] {
        check(Density::Compact, dark, hover_a_tab);
    }
}

#[test]
fn an_apps_own_label_reads_under_the_pointer() {
    check_look(GREY_IN_LIGHT, Density::Compact, false, hover_a_tab);
    check_look(GREY_IN_DARK, Density::Compact, true, hover_a_tab);
}
