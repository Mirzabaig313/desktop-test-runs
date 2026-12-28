//! Prints the GPU time of a frame with glass on this Mac. Run it by hand: `CARGO_INCREMENTAL=0
//! cargo test -p framebind-gallery --release glass_gpu_time -- --ignored --nocapture`.
//!
//! A GPU slows its clock while it waits, so equal frames take unequal times. The cases take turns
//! in many short rounds, and the smallest time is the one to compare.

use framebind_core::{Scene, signal};
use framebind_render::backend::RenderError;
use framebind_render::testing::metal::Renderer;

use super::Shown;
use crate::scene_set::glass::material::Material;
use crate::scene_set::{Config, Controls, SceneId};

/// The rounds, the frames of a case in each, and how many of those are drawn before a time is
/// taken. A GPU time arrives two or three draws late, so the first belong to the case before.
const ROUNDS: usize = 12;
const FRAMES: usize = 20;
const WARM_UP: usize = 6;

/// The smallest and the median, in microseconds.
fn summary(mut times: Vec<u64>) -> String {
    times.sort_unstable();
    let us = |ns: &u64| format!("{:.0}", *ns as f64 / 1000.0);
    let median = times.get(times.len() / 2);
    match (times.first(), median) {
        (Some(least), Some(median)) => format!("{}/{}", us(least), us(median)),
        _ => "--".to_owned(),
    }
}

/// One way to draw a scene, on a renderer of its own.
struct Case {
    name: &'static str,
    metal: Renderer,
    shown: Shown,
    scenes: Vec<Scene>,
    /// Forget the backdrops before each frame, so that all are drawn and blurred again.
    forget: bool,
    frame_ns: Vec<u64>,
    glass_ns: Vec<u64>,
    reused: usize,
}

impl Case {
    /// The settled second frame of `id`, with surfaces of glass or solid. Every case draws the same
    /// frame. `Ok(None)` without a Metal device.
    fn new(
        name: &'static str,
        id: SceneId,
        (solid, forget, material): (bool, bool, Material),
    ) -> Result<Option<Case>, RenderError> {
        let controls = move || Controls {
            solid_glass: solid,
            material: signal(material),
            ..Controls::new()
        };
        let mut shown = Shown::with_controls(id, Config::POCO, false, controls);
        let Some(mut metal) = Renderer::new(shown.surface)? else {
            return Ok(None);
        };
        let mut scenes = Vec::new();
        for frame in &id.frames()[..2] {
            let scene = shown.draw(frame);
            let uploads = shown.app.text_painter_mut().take_uploads();
            metal.draw(&scene, uploads, shown.clear)?;
            scenes.push(scene);
        }
        scenes.remove(0);
        Ok(Some(Case {
            name,
            forget,
            metal,
            shown,
            scenes,
            frame_ns: Vec::new(),
            glass_ns: Vec::new(),
            reused: 0,
        }))
    }

    fn round(&mut self) -> Result<(), RenderError> {
        let frames = self.scenes.iter().cycle().take(FRAMES).enumerate();
        for (i, scene) in frames {
            if self.forget {
                self.metal.forget_glass_backdrops();
            }
            self.metal.draw(scene, Vec::new(), self.shown.clear)?;
            if i < WARM_UP {
                continue;
            }
            let report = self.metal.frame_report(scene);
            self.reused = report.cost.glass.reused;
            self.frame_ns.extend(report.gpu_ns);
            // A frame that reused its backdrops has no glass pass, and the report still holds an
            // older time.
            if self.reused == 0 {
                self.glass_ns.extend(report.glass_gpu_ns);
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "a measurement, run by hand"]
fn glass_gpu_time() -> Result<(), RenderError> {
    for id in [SceneId::GlassBars, SceneId::GlassSheet] {
        let mut cases = Vec::new();
        let mut ways = vec![
            ("solid boxes", (true, false, Material::Regular)),
            (
                "glass, backdrop drawn again",
                (false, true, Material::Regular),
            ),
            ("glass, backdrop kept", (false, false, Material::Regular)),
        ];
        // Clear's light blur has a texture of its own. Only the bars take a material.
        if id == SceneId::GlassBars {
            ways.push((
                "clear, backdrop drawn again",
                (false, true, Material::Clear),
            ));
            ways.push(("clear, backdrop kept", (false, false, Material::Clear)));
        }
        for (name, how) in ways {
            let Some(case) = Case::new(name, id, how)? else {
                return Ok(());
            };
            cases.push(case);
        }
        for _ in 0..ROUNDS {
            for case in &mut cases {
                case.round()?;
            }
        }
        for case in cases {
            println!(
                "glass gpu | {} | {} | least/median us: frame={} glass_pass={} reused={}",
                id.name(),
                case.name,
                summary(case.frame_ns),
                summary(case.glass_ns),
                case.reused
            );
        }
    }
    Ok(())
}
