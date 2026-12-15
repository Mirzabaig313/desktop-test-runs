//! What the Metal renderer wipes and when: staging before its next use, an atlas before the
//! texture goes, and the ring, staging and readback buffers when the renderer is dropped (or
//! none of them when the GPU may still read them).

use super::super::Renderer;
use super::super::atlas::Atlases;
use super::super::leak::leaked_by;
use super::{atlas_uploads, draw_image, metal_or_skip, surface};
use crate::backend::{Atlas, TextureUpload, wiped_by};
use crate::color::Rgba;
use crate::frame::RING_BYTES;
use crate::scene::Scene;
use crate::staging::KEEP_STAGING_BYTES;

const CLEAR: Rgba = Rgba(0, 0, 0, 255);

/// The bytes the staging of `uploads` takes, as the plan places them.
fn staged_bytes(uploads: &[TextureUpload]) -> u64 {
    Atlases::new().plans(uploads)[1].staging_bytes
}

#[test]
fn staging_is_wiped_before_its_next_use() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(8))) else {
        return;
    };
    let uploads = atlas_uploads();
    let staged = staged_bytes(&uploads);
    assert!(staged > 0);
    let scene = Scene::default();
    // Slot 0 uploads, slot 1 uploads nothing, slot 0 is used again.
    draw_image(&mut renderer, &scene, uploads, CLEAR);
    draw_image(&mut renderer, &scene, Vec::new(), CLEAR);
    let wiped = wiped_by(|| {
        renderer
            .draw(&scene, Vec::new(), CLEAR)
            .expect("the frame draws");
    });
    assert_eq!(wiped as u64, staged);
}

/// Fills the `atlas` with a region of nonzero bytes, then replaces it with a larger texture in a
/// second frame, and checks the replaced texture holds zeros.
fn replaced_atlas_is_zeroed(atlas: Atlas) {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(8))) else {
        return;
    };
    let uploads: Vec<_> = atlas_uploads()
        .into_iter()
        .filter(|upload| upload.atlas() == Some(atlas))
        .collect();
    let scene = Scene::default();
    draw_image(&mut renderer, &scene, uploads, CLEAR);
    let kept = renderer
        .atlas_texture(atlas)
        .expect("the atlas has a texture");
    let filled = renderer
        .read_texture(&kept)
        .expect("the texture reads back");
    assert!(
        filled.iter().any(|byte| *byte != 0),
        "the atlas holds pixels"
    );
    let resize = match atlas {
        Atlas::Grey => TextureUpload::Resize(16),
        Atlas::Color => TextureUpload::ColorResize(16),
    };
    draw_image(&mut renderer, &scene, vec![resize], CLEAR);
    let after = renderer
        .read_texture(&kept)
        .expect("the texture reads back");
    assert_eq!(after.len(), filled.len());
    assert!(
        after.iter().all(|byte| *byte == 0),
        "the old texture is zeroed"
    );
}

#[test]
fn an_atlas_is_cleared_before_release() {
    replaced_atlas_is_zeroed(Atlas::Grey);
    replaced_atlas_is_zeroed(Atlas::Color);
}

#[test]
fn drop_wipes_ring_staging_and_readback() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    draw_image(&mut renderer, &Scene::default(), atlas_uploads(), CLEAR);
    let wiped = wiped_by(move || drop(renderer));
    assert_eq!(wiped as u64, RING_BYTES + KEEP_STAGING_BYTES + 4 * 16 * 16);
}

#[test]
fn reading_a_frame_wipes_the_readback_buffer() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    renderer
        .draw(&Scene::default(), Vec::new(), CLEAR)
        .expect("the frame draws");
    let wiped = wiped_by(|| {
        renderer.read_image().expect("the frame reads back");
    });
    assert_eq!(wiped as u64, 4 * 16 * 16);
}

#[test]
fn a_failed_drop_wait_wipes_nothing() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    draw_image(&mut renderer, &Scene::default(), atlas_uploads(), CLEAR);
    // The seam releases once and drops the renderer, whose `Drop` then does nothing more.
    let mut wiped = 0;
    let leaked = leaked_by(|| wiped = wiped_by(move || renderer.drop_after_failed_wait()));
    assert_eq!(wiped, 0);
    assert_eq!(leaked, 3, "the target and two atlas textures");
}

#[test]
fn drop_clears_the_atlases() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    draw_image(&mut renderer, &Scene::default(), atlas_uploads(), CLEAR);
    let kept = [Atlas::Grey, Atlas::Color].map(|atlas| {
        let texture = renderer
            .atlas_texture(atlas)
            .expect("the atlas has a texture");
        let filled = renderer
            .read_texture(&texture)
            .expect("the texture reads back");
        assert!(
            filled.iter().any(|byte| *byte != 0),
            "the atlas holds pixels"
        );
        texture
    });
    drop(renderer);
    let Some(mut reader) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    for texture in &kept {
        let after = reader
            .read_texture(texture)
            .expect("the texture reads back");
        assert!(
            after.iter().all(|byte| *byte == 0),
            "the dropped atlas is zeroed"
        );
    }
}

/// The colour a test draws, so the target texture holds nonzero bytes.
const DRAWN: Rgba = Rgba(200, 100, 50, 255);

#[test]
fn drop_clears_the_target_texture() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    draw_image(&mut renderer, &Scene::default(), Vec::new(), DRAWN);
    let texture = renderer.target_texture();
    let filled = renderer
        .read_texture(&texture)
        .expect("the texture reads back");
    assert!(
        filled.iter().any(|byte| *byte != 0),
        "the target holds the frame"
    );
    drop(renderer);
    let Some(mut reader) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    let after = reader
        .read_texture(&texture)
        .expect("the texture reads back");
    assert_eq!(after.len(), filled.len());
    assert!(
        after.iter().all(|byte| *byte == 0),
        "the dropped target is zeroed"
    );
}

/// When the clear cannot run to an end, the buffers are still wiped (the GPU is idle) and the
/// textures are left as they are, handed to a leak: the target's and both atlases'.
#[test]
fn a_failed_clear_wipes_buffers_and_leaks_textures() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    draw_image(&mut renderer, &Scene::default(), atlas_uploads(), DRAWN);
    let target = renderer.target_texture();
    let mut wiped = 0;
    let leaked = leaked_by(|| wiped = wiped_by(move || renderer.drop_after_failed_clear()));
    assert_eq!(wiped as u64, RING_BYTES + KEEP_STAGING_BYTES + 4 * 16 * 16);
    assert_eq!(leaked, 3, "the target and two atlas textures");
    let Some(mut reader) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    let after = reader
        .read_texture(&target)
        .expect("the texture reads back");
    assert!(after.iter().any(|byte| *byte != 0), "not cleared");
}

#[test]
fn a_clean_drop_leaks_no_texture() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    draw_image(&mut renderer, &Scene::default(), atlas_uploads(), DRAWN);
    assert_eq!(leaked_by(move || drop(renderer)), 0);
}
