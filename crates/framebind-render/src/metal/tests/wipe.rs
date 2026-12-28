//! What the Metal renderer wipes, and when.

use super::super::Renderer;
use super::super::owed;
use super::super::render_core::FIRST_RINGS_BYTES;
use super::{atlas_uploads, draw_image, metal_or_skip, surface};
use crate::backend::{Atlas, TextureUpload, wiped_by};
use crate::color::Rgba;
use crate::scene::Scene;

const CLEAR: Rgba = Rgba(0, 0, 0, 255);

/// The CPU writes them into the atlas, so there is no copy to wipe.
#[test]
fn glyphs_pass_through_no_staging_buffer() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(8))) else {
        return;
    };
    let scene = Scene::default();
    for uploads in [atlas_uploads(), Vec::new(), Vec::new()] {
        draw_image(&mut renderer, &scene, uploads, CLEAR);
        let staging = &renderer.core.staging;
        assert!(staging.iter().all(|slot| slot.buffer.is_none()));
    }
}

/// A second frame replaces the filled atlas with a larger one.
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
    assert_eq!(wiped as u64, FIRST_RINGS_BYTES + 4 * 16 * 16);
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
    let wiped = wiped_by(move || renderer.drop_after_failed_wait());
    assert_eq!(wiped, 0);
    let kept = "the target and two atlas textures, and two instance buffers";
    assert_eq!(owed::waiting(), (3, 2), "{kept}");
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

/// Nonzero in every channel.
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

#[test]
fn a_failed_clear_wipes_buffers_and_keeps_textures() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    draw_image(&mut renderer, &Scene::default(), atlas_uploads(), DRAWN);
    let target = renderer.target_texture();
    let wiped = wiped_by(move || renderer.drop_after_failed_clear());
    assert_eq!(wiped as u64, FIRST_RINGS_BYTES + 4 * 16 * 16);
    assert_eq!(owed::waiting(), (1, 0), "the target");
    let Some(mut reader) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    let after = reader
        .read_texture(&target)
        .expect("the texture reads back");
    assert!(after.iter().any(|byte| *byte != 0), "not cleared");
}

#[test]
fn a_clean_drop_keeps_no_texture() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    draw_image(&mut renderer, &Scene::default(), atlas_uploads(), DRAWN);
    drop(renderer);
    assert_eq!(owed::waiting(), (0, 0));
}
