//! The scene set on Direct3D 11 against the reference renderer, on the GPU's adapter and on WARP.
//! Glass is drawn as its solid fallback, as the reference's `render` does.

use framebind_render::backend::RenderError;
use framebind_render::d3d::D3dDevice;
use framebind_render::testing::d3d::Renderer;
use framebind_render::testing::reference::{compare_rgba, render};

use super::{Shown, scene_jobs, theme_name};
use crate::scene_set::{Config, SceneId};

/// The largest difference allowed in any channel of any pixel. The same as
/// `MAX_METAL_CHANNEL_DELTA` in `metal.rs`.
const MAX_D3D_CHANNEL_DELTA: u8 = 4;

type Job = (SceneId, Config, bool);

/// Draws every frame of `job` on both renderers. Returns the number of frames and a line for each
/// outside the bound.
///
/// # Errors
///
/// The first error of the renderer, with a warning counted as one.
fn check_job(job: Job, device: D3dDevice) -> Result<(u64, Vec<String>), RenderError> {
    let (id, config, dark) = job;
    let mut shown = Shown::new(id, config, dark);
    let mut renderer = Renderer::new(shown.surface, device)?;
    let mut compared = 0;
    let mut failures = Vec::new();
    for frame in id.frames() {
        let scene = shown.draw(frame);
        // `take_uploads` drains, so both renderers read this one list.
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

/// Draws the whole scene set on `device` against the bound.
///
/// # Panics
///
/// Unless every frame was compared and is within the bound.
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

/// Run by hand on Windows: `cargo test -p framebind-gallery
/// warp_draws_the_scene_set_within_the_bound -- --ignored`.
#[test]
#[ignore = "the whole scene set on WARP; run on Windows by hand and when Direct3D code changes"]
fn warp_draws_the_scene_set_within_the_bound() -> Result<(), RenderError> {
    assert_scene_set_within_bound(D3dDevice::Warp)
}

/// Run by hand on Windows: `cargo test -p framebind-gallery every_frame_stays_within_the_d3d_bound
/// -- --ignored`. Without a GPU driver it uses the Basic Render Driver.
#[test]
#[ignore = "the whole scene set on the GPU's adapter; run on Windows by hand and when Direct3D code changes"]
fn every_frame_stays_within_the_d3d_bound() -> Result<(), RenderError> {
    assert_scene_set_within_bound(D3dDevice::Hardware)
}
