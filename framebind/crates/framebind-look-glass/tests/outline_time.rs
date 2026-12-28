//! Prints the GPU time that glass outlines add to a frame. Run it by hand on a Mac:
//! `cargo test -p framebind-look-glass --release --test outline_time -- --ignored --nocapture`
#![cfg(target_vendor = "apple")]

use framebind_core::{
    BuildCx, Density, Dimension, ElementId, GlassLevel, GlassStyle, LayoutStyle, Offsets, Position,
    Rgba, Visual,
};
use framebind_look_glass::GLASS;
use framebind_render::backend::RenderError;
use framebind_render::geometry::Size;
use framebind_render::testing::metal::Renderer;
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{LookInput, Material, MaterialRole};

/// An iPhone's screen.
const SURFACE: Size = Size { w: 1206, h: 2622 };
const SCALE: f32 = 3.0;
/// A bar, five buttons and a card: x, y, width and height in dp, and the radius. They are far
/// enough apart to share one glass layer.
const SHAPES: [([f32; 4], f32); 7] = [
    ([16.0, 60.0, 370.0, 62.0], 31.0),
    ([40.0, 190.0, 44.0, 44.0], 22.0),
    ([300.0, 235.0, 44.0, 44.0], 22.0),
    ([40.0, 350.0, 44.0, 44.0], 22.0),
    ([300.0, 395.0, 44.0, 44.0], 22.0),
    ([40.0, 480.0, 44.0, 44.0], 22.0),
    ([16.0, 640.0, 370.0, 200.0], 26.0),
];
const ROUNDS: usize = 24;
const FRAMES: usize = 20;
const WARM_UP: usize = 6;

fn page(outlines: bool) -> TestApp {
    let theme = GLASS.theme(LookInput::new(false, Density::Touch));
    let Material::Glass(tokens) = theme.materials.get(MaterialRole::Bar) else {
        panic!("a bar is glass");
    };
    let mut style: GlassStyle = tokens.at(GlassLevel::DEFAULT);
    if !outlines {
        style.outline = None;
    }
    let config = TestAppConfig {
        width_px: SURFACE.w,
        height_px: SURFACE.h,
        scale: SCALE,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        move |cx: &mut BuildCx| -> ElementId {
            let root = cx.element();
            let kids = SHAPES.map(|([x, y, w, h], radius)| {
                let e = cx.element();
                cx.bind_layout(e, move || LayoutStyle {
                    position: Position::Absolute,
                    inset: Offsets {
                        start: Some(x),
                        top: Some(y),
                        ..Offsets::default()
                    },
                    width: Dimension::Dp(w),
                    height: Dimension::Dp(h),
                    ..LayoutStyle::default()
                });
                cx.bind_visual(e, move || Visual::default().radii([radius; 4]).glass(style));
                e
            });
            cx.set_children(root, &kids);
            root
        }
    });
    app.settle();
    app
}

#[test]
#[ignore = "a measurement, run by hand"]
fn outline_gpu_time() -> Result<(), RenderError> {
    let white = Rgba(255, 255, 255, 255);
    let mut cases = Vec::new();
    for (name, outlines) in [("without outlines", false), ("with outlines", true)] {
        let Some(metal) = Renderer::new(SURFACE)? else {
            println!("outline gpu | no Metal device");
            return Ok(());
        };
        cases.push((name, page(outlines), metal, Vec::new()));
    }
    for _ in 0..ROUNDS {
        for (_, app, metal, times) in &mut cases {
            for i in 0..FRAMES {
                metal.draw(app.scene(), Vec::new(), white)?;
                let report = metal.frame_report(app.scene());
                assert_eq!(report.cost.glass.surfaces, SHAPES.len(), "all are glass");
                if i >= WARM_UP {
                    times.extend(report.gpu_ns);
                }
            }
        }
    }
    for (name, app, _, mut times) in cases {
        times.sort_unstable();
        let us = |at: usize| times.get(at).map_or(0.0, |ns| *ns as f64 / 1000.0);
        let shadows = framebind_core::testing::instances(app.scene()).shadows;
        println!(
            "outline gpu | {name} | dark shapes {} | least/median us: {:.0}/{:.0} of {}",
            shadows.len(),
            us(0),
            us(times.len() / 2),
            times.len()
        );
    }
    Ok(())
}
