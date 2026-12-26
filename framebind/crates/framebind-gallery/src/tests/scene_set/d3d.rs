//! The scene set drawn on Direct3D 11 beside the reference renderer (Windows), every frame held to
//! the bound: on the GPU's adapter and on WARP. Each glass surface is its fallback quad, as the
//! reference's `render` draws it. A build with no Direct3D bytecode fails both at the renderer's
//! open (`Unsupported("d3d shaders not compiled")`).

use framebind_render::backend::RenderError;
use framebind_render::d3d::D3dDevice;
use framebind_render::testing::d3d::Renderer;
use framebind_render::testing::reference::{compare_rgba, render};

use super::{Shown, scene_jobs, theme_name};
use crate::scene_set::{Config, SceneId};

/// The largest channel difference Direct3D 11 may show against the CPU reference on any pixel, any
/// number of pixels at 1 to it: the bound the maintainer set for Metal on the scene set
/// (D-RENDER-24), `MAX_METAL_CHANNEL_DELTA` in `metal.rs`; the two change together.
const MAX_D3D_CHANNEL_DELTA: u8 = 4;

/// One job of the scene set: a scene at a configuration in the light or dark theme.
type Job = (SceneId, Config, bool);

/// Draws every frame of `job` on `device` and on the reference from one upload stream. Returns how
/// many frames it compared and the line of each outside the bound: names and counts, no pixel.
///
/// # Errors
/// The first error of `Renderer::new` or `Renderer::draw`, a warning of a frame included.
fn check_job(job: Job, device: D3dDevice) -> Result<(u64, Vec<String>), RenderError> {
    let (id, config, dark) = job;
    let mut shown = Shown::new(id, config, dark);
    let mut renderer = Renderer::new(shown.surface, device)?;
    let mut compared = 0;
    let mut failures = Vec::new();
    for frame in id.frames() {
        let scene = shown.draw(frame);
        // `take_uploads` drains, so once per frame: both renderers read this one stream.
        let uploads = shown.app.text_painter_mut().take_uploads();
        shown.atlases.apply(&uploads);
        let reference = render(&scene, shown.clear, shown.surface, &shown.atlases).image;
        let drawn = renderer.draw(&scene, uploads, shown.clear)?;
        compared += 1;
        let difference = compare_rgba(&reference.pixels, &drawn.pixels, reference.width);
        if difference.max_channel_delta > MAX_D3D_CHANNEL_DELTA {
            failures.push(format!(
                "d3d | {} | {} | {} | {} | max_channel_delta={} differing_pixels={}",
                id.name(),
                frame.name,
                config.name,
                theme_name(dark),
                difference.max_channel_delta,
                difference.differing_pixels
            ));
        }
    }
    Ok((compared, failures))
}

/// Draws the whole scene set on `device` and checks each frame against the bound.
///
/// # Panics
/// Unless the run compared every frame of the set and found none outside the bound; the message
/// counts the failing frames and lists their lines.
fn assert_scene_set_within_bound(device: D3dDevice) -> Result<(), RenderError> {
    let (mut compared, mut expected, mut failures) = (0, 0, Vec::new());
    for job in scene_jobs() {
        expected += job.0.frames().len() as u64;
        let (frames, lines) = check_job(job, device)?;
        compared += frames;
        failures.extend(lines);
    }
    assert_eq!(compared, expected, "the run did not draw every frame");
    assert!(expected > 0, "the run holds no frame");
    assert!(
        failures.is_empty(),
        "{} frames are outside the bound:\n{}",
        failures.len(),
        failures.join("\n")
    );
    Ok(())
}

/// The whole scene set on WARP holds the bound. Run on Windows by hand and when Direct3D code
/// changes: `cargo test -p framebind-gallery warp_draws_the_scene_set_within_the_bound -- --ignored`.
#[test]
#[ignore = "the whole scene set on WARP; run on Windows by hand and when Direct3D code changes"]
fn warp_draws_the_scene_set_within_the_bound() -> Result<(), RenderError> {
    assert_scene_set_within_bound(D3dDevice::Warp)
}

/// The whole scene set on the GPU's adapter holds the bound (on a machine with no GPU driver, the
/// Basic Render Driver). Run on Windows by hand and when Direct3D code changes:
/// `cargo test -p framebind-gallery every_frame_stays_within_the_d3d_bound -- --ignored`.
#[test]
#[ignore = "the whole scene set on the GPU's adapter; run on Windows by hand and when Direct3D code changes"]
fn every_frame_stays_within_the_d3d_bound() -> Result<(), RenderError> {
    assert_scene_set_within_bound(D3dDevice::Hardware)
}
