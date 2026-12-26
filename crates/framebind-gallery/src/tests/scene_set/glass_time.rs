//! The GPU time of a frame with glass on this Mac, a measurement run by hand:
//! `CARGO_INCREMENTAL=0 cargo test -p framebind-gallery --release glass_gpu_time -- --ignored --nocapture`.
//! It holds no time to a limit: the test prints names and numbers only.
//!
//! A GPU that waits between frames slows its clock, so equal frames take unequal times. Each case is
//! drawn in many short rounds, in turn with the others, and its smallest time is printed beside the
//! median: the smallest is the one that compares.

use framebind_core::{Scene, signal};
use framebind_render::backend::RenderError;
use framebind_render::testing::metal::Renderer;

use super::Shown;
use crate::scene_set::glass::material::Material;
use crate::scene_set::{Config, Controls, SceneId};

/// How many rounds, how many frames of a case in each, and how many of those are drawn before a time is
/// taken: a GPU time is read two or three draws late, so the first reads are of the case before.
const ROUNDS: usize = 12;
const FRAMES: usize = 20;
const WARM_UP: usize = 6;

/// The smallest of `times` and their median, in microseconds; `--` of none.
fn summary(mut times: Vec<u64>) -> String {
    times.sort_unstable();
    let us = |ns: &u64| format!("{:.0}", *ns as f64 / 1000.0);
    let median = times.get(times.len() / 2);
    match (times.first(), median) {
        (Some(least), Some(median)) => format!("{}/{}", us(least), us(median)),
        _ => "--".to_owned(),
    }
}

/// One way to draw a scene: its frames in turn, on a renderer of its own.
struct Case {
    name: &'static str,
    metal: Renderer,
    shown: Shown,
    scenes: Vec<Scene>,
    /// Forget the backdrop keys before each frame.
    forget: bool,
    frame_ns: Vec<u64>,
    glass_ns: Vec<u64>,
    reused: usize,
}

impl Case {
    /// `id`'s second frame, the settled one, again and again, with its surfaces of glass or solid, and
    /// with the backdrop keys forgotten before each frame (every backdrop drawn and blurred again, as
    /// when it changes) or kept (none is). Every case draws the same frame, so their times compare.
    /// `Ok(None)` without a Metal device.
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
            // A frame that kept its backdrops has no glass pass: the report holds an older one's time.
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
        // Clear reads the light blur, which has a texture of its own; only the bars take a material.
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
