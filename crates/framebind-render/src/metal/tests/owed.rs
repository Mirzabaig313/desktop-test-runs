//! What a renderer leaves when it cannot clear. The next renderer clears it, and only then is it
//! freed.

use objc2_metal::{MTLCommandQueue, MTLPixelFormat, MTLStorageMode};

use super::super::Renderer;
use super::super::atlas::sampled_texture;
use super::super::flow::{BufferState, NOT_PERMITTED};
use super::super::owed::{self, MAX_OWED_TEXTURES, Owed, Texture};
use super::super::released::Released;
use super::super::render_core::FIRST_RINGS_BYTES;
use super::slots::stall_slot;
use super::{
    CLEAR, atlas_uploads, draw_image, holds_pixels, metal_or_skip, surface, with_gpu,
    with_short_waits, with_told_state,
};
use crate::backend::{Atlas, TextureUpload, wiped_by};
use crate::scene::Scene;

fn renderer() -> Option<Renderer> {
    metal_or_skip(|| Renderer::new(surface(8)))
}

/// A renderer that drew a frame with both atlases filled, and their textures.
fn filled() -> Option<(Renderer, [Texture; 2])> {
    let mut renderer = renderer()?;
    draw_image(&mut renderer, &Scene::default(), atlas_uploads(), CLEAR);
    let textures =
        [Atlas::Grey, Atlas::Color].map(|atlas| renderer.atlas_texture(atlas).expect("filled"));
    Some((renderer, textures))
}

/// How many of `textures` hold a byte that is not zero.
fn with_pixels(reader: &mut Renderer, textures: &[Texture]) -> usize {
    let holds = |texture: &&Texture| {
        let bytes = reader.read_texture(texture).expect("it reads back");
        bytes.iter().any(|byte| *byte != 0)
    };
    textures.iter().filter(holds).count()
}

#[test]
fn a_refused_drop_clear_keeps_all_but_the_atlases() {
    for state in [BufferState::Failed(NOT_PERMITTED), BufferState::Failed(3)] {
        let Some((renderer, atlases)) = filled() else {
            return;
        };
        let wiped = wiped_by(|| with_told_state(state, || drop(renderer)));
        assert_eq!(wiped as u64, FIRST_RINGS_BYTES + 4 * 8 * 8);
        assert_eq!(owed::waiting(), (1, 0), "{state:?}: the target");
        let zeroed = !atlases.iter().any(|atlas| holds_pixels(atlas));
        assert!(zeroed, "{state:?}: by the CPU");
        drop(self::renderer());
        assert_eq!(owed::waiting(), (0, 0), "{state:?}: taken up");
    }
}

#[test]
fn a_drop_clear_still_open_keeps_its_buffer() {
    let Some((renderer, _)) = filled() else {
        return;
    };
    with_short_waits(|| with_told_state(BufferState::Pending, || drop(renderer)));
    let (textures, _) = owed::waiting();
    assert_eq!(textures, 1, "the target");
}

#[test]
fn the_next_renderer_clears_before_it_frees() {
    let Some((renderer, _)) = filled() else {
        return;
    };
    let textures = [renderer.target_texture()];
    renderer.drop_after_failed_clear();
    assert_eq!(owed::waiting().0, 1);
    let Some(mut next) = self::renderer() else {
        return;
    };
    assert_eq!(owed::waiting().0, 0, "taken up");
    assert_eq!(with_pixels(&mut next, &textures), 1, "not cleared so far");
    draw_image(&mut next, &Scene::default(), Vec::new(), CLEAR);
    assert_eq!(
        with_pixels(&mut next, &textures),
        0,
        "its first frame clears"
    );
    assert_eq!(
        next.core.released.all().count(),
        1,
        "held to its frame's end"
    );
    for left in [1, 0] {
        draw_image(&mut next, &Scene::default(), Vec::new(), CLEAR);
        assert_eq!(next.core.released.all().count(), left);
    }
}

#[test]
fn a_renderer_that_draws_nothing_clears_too() {
    let Some((renderer, _)) = filled() else {
        return;
    };
    let textures = [renderer.target_texture()];
    renderer.drop_after_failed_clear();
    drop(self::renderer());
    let Some(mut reader) = self::renderer() else {
        return;
    };
    assert_eq!(with_pixels(&mut reader, &textures), 0);
}

#[test]
fn what_a_running_frame_uses_is_not_taken() {
    let Some((mut renderer, _)) = filled() else {
        return;
    };
    stall_slot(&mut renderer, 1);
    let wiped = wiped_by(|| with_short_waits(|| drop(renderer)));
    assert_eq!(wiped, 0, "the GPU may still read them");
    let kept = (3, 2);
    assert_eq!(owed::waiting(), kept, "with two instance buffers");
    drop(self::renderer());
    assert_eq!(owed::waiting(), kept, "the frame has not ended");
}

#[test]
fn past_the_bound_it_is_leaked() {
    with_gpu(|gpu| {
        let texture = || {
            sampled_texture(
                &gpu.device,
                MTLPixelFormat::R8Unorm,
                [1, 1],
                MTLStorageMode::Private,
            )
            .expect("a texture")
        };
        let owed = |count: usize| Owed {
            device: gpu.device.clone(),
            textures: (0..count).map(|_| texture()).collect(),
            buffers: Vec::new(),
            running: Vec::new(),
        };
        owed::keep(owed(MAX_OWED_TEXTURES - 1));
        owed::keep(owed(2));
        assert_eq!(owed::waiting().0, MAX_OWED_TEXTURES - 1, "the two are not");
        owed::keep(owed(1));
        assert_eq!(owed::take(&gpu.device).len(), MAX_OWED_TEXTURES);
    });
}

#[test]
fn a_replaced_atlas_waits_for_its_frame() {
    let Some((mut renderer, textures)) = filled() else {
        return;
    };
    let resize = vec![TextureUpload::Resize(16)];
    draw_image(&mut renderer, &Scene::default(), resize, CLEAR);
    assert_eq!(
        renderer.core.released.all().count(),
        1,
        "held after the commit"
    );
    // The slot's next use reads the frame as refused, which ends the loop and leaves the old
    // texture to the drop.
    draw_image(&mut renderer, &Scene::default(), Vec::new(), CLEAR);
    let refused = BufferState::Failed(NOT_PERMITTED);
    let drawn = with_told_state(refused, || {
        renderer.draw(&Scene::default(), Vec::new(), CLEAR)
    });
    assert!(drawn.is_err());
    assert_eq!(renderer.core.released.all().count(), 1);
    drop(textures);
}

#[test]
fn a_refused_glass_release_waits_for_a_clear() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let texture = {
        let device = &renderer.core.gpu.device;
        sampled_texture(
            device,
            MTLPixelFormat::RGBA8Unorm,
            [4, 4],
            MTLStorageMode::Private,
        )
        .expect("a texture")
    };
    renderer.core.glass.retired().push(texture);
    let refused = with_told_state(BufferState::Failed(NOT_PERMITTED), || {
        renderer.core.release_glass_targets()
    });
    assert!(refused.is_err());
    assert_eq!(renderer.core.released.pending().len(), 1);
    renderer.core.release_glass_targets().expect("cleared");
    assert!(renderer.core.released.pending().is_empty());
}

#[test]
fn an_uncommitted_clear_leaves_its_textures() {
    with_gpu(|gpu| {
        let texture = sampled_texture(
            &gpu.device,
            MTLPixelFormat::R8Unorm,
            [1, 1],
            MTLStorageMode::Private,
        )
        .expect("a texture");
        let mut released = Released::new(vec![texture]);
        let buffer = gpu.queue.commandBuffer().expect("a buffer");
        released.encode_clears(&buffer).expect("encoded");
        assert_eq!(released.pending().len(), 1);
        assert!(!released.waits_for(0));
        released.committed(0);
        assert!(released.waits_for(0) && released.pending().is_empty());
        released.settle(1);
        assert!(
            released.waits_for(0),
            "slot 1's end says nothing of slot 0's"
        );
        released.settle(0);
        assert_eq!(released.all().count(), 0);
    });
}
