//! The outline and the shadow of the Glass look's glass over flat greys, drawn by the CPU reference
//! and compared with Apple's pixels.

use framebind_core::{
    BuildCx, Density, Dimension, ElementId, GlassLevel, GlassMaterial, GlassStyle, LayoutStyle,
    Offsets, Position, Rgba, Visual,
};
use framebind_look_glass::GLASS;
use framebind_render::geometry::Size;
use framebind_render::testing::reference::{ReferenceAtlases, render_glass};
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{LookInput, Material, MaterialRole};

const SCALE: f32 = 2.0;
/// How far the surface lies from the page's edges.
const INSET_DP: f32 = 60.0;

fn style(dark: bool, material: GlassMaterial, role: MaterialRole) -> GlassStyle {
    let input = LookInput::new(dark, Density::Touch);
    let theme = GLASS.theme(input.with_glass_material(material));
    let Material::Glass(tokens) = theme.materials.get(role) else {
        panic!("{role:?} is glass");
    };
    tokens.at(GlassLevel::DEFAULT)
}

/// The grey just above, below and left of a `w` by `h` dp surface, on a page of the grey `ground`.
fn outside(style: GlassStyle, (w, h, radius): (f32, f32, f32), ground: u8) -> [i32; 3] {
    let px = |dp: f32| (dp * SCALE) as u32;
    let size = Size {
        w: px(w + 2.0 * INSET_DP),
        h: px(h + 2.0 * INSET_DP),
    };
    let config = TestAppConfig {
        width_px: size.w,
        height_px: size.h,
        scale: SCALE,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        move |cx: &mut BuildCx| -> ElementId {
            let (root, glass) = (cx.element(), cx.element());
            cx.bind_layout(glass, move || LayoutStyle {
                position: Position::Absolute,
                inset: Offsets {
                    start: Some(INSET_DP),
                    top: Some(INSET_DP),
                    ..Offsets::default()
                },
                width: Dimension::Dp(w),
                height: Dimension::Dp(h),
                ..LayoutStyle::default()
            });
            cx.bind_visual(glass, move || {
                Visual::default().radii([radius; 4]).glass(style)
            });
            cx.set_children(root, &[glass]);
            root
        }
    });
    app.settle();
    let page = Rgba(ground, ground, ground, 255);
    let image = render_glass(app.scene(), page, size, &ReferenceAtlases::new());
    let (left, top) = (px(INSET_DP), px(INSET_DP));
    let (middle, half) = (left + px(w) / 2, top + px(h) / 2);
    [(middle, top - 1), (middle, top + px(h)), (left - 1, half)]
        .map(|(x, y)| i32::from(image.pixel(x, y)[1]))
}

/// The shapes that Apple's glass was captured in: width, height and radius.
const CAPSULE: (f32, f32, f32) = (127.0, 36.0, 18.0);
const CARD: (f32, f32, f32) = (260.0, 150.0, 24.0);

/// The largest difference from Apple's pixels, in levels. Our line has one alpha, while Apple's
/// grows stronger over a darker page.
const NEAR: i32 = 32;

#[test]
fn the_outline_is_near_apples() {
    // Pixels of macOS 27.3 at 2x with the slider at 0.5.
    let regular = GlassMaterial::Regular;
    let clear = GlassMaterial::Clear;
    for (dark, material, shape, ground, apple) in [
        (false, regular, CAPSULE, 255, [235, 232, 191]),
        (false, regular, CARD, 255, [226, 214, 173]),
        (false, regular, CAPSULE, 128, [108, 107, 67]),
        (false, regular, CARD, 128, [104, 99, 59]),
        (true, regular, CAPSULE, 128, [128, 126, 67]),
        (true, regular, CARD, 128, [122, 114, 50]),
        (true, regular, CARD, 64, [61, 57, 21]),
        (false, clear, CARD, 255, [255, 255, 191]),
        (true, clear, CARD, 128, [128, 128, 64]),
        // The line is outside the surface, so black stays black.
        (false, regular, CARD, 0, [0, 0, 0]),
        (true, regular, CARD, 0, [0, 0, 0]),
    ] {
        let ours = outside(style(dark, material, MaterialRole::Bar), shape, ground);
        for (at, (ours, apple)) in ["above", "below", "left"]
            .iter()
            .zip(ours.iter().zip(apple))
        {
            let what = format!("dark {dark} {material:?} {shape:?} over {ground}, {at}");
            assert!((ours - apple).abs() <= NEAR, "{what}: {ours} for {apple}");
        }
    }
}
