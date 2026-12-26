//! Atlas uploads on a real Metal device: every step reaches the atlas texture as the reference
//! atlases (which apply the same plan on the CPU) say, byte for byte.

use objc2::rc::Retained;
use objc2_metal::MTLCommandQueue;

use super::super::atlas::Atlases;
use super::super::released::Released;
use super::super::{MAX_TEXTURE_SIDE_PX, Renderer};
use super::{draw_image, metal_or_skip, surface, with_gpu};
use crate::backend::{Atlas, TextureUpload, Warning, wiped_by};
use crate::color::Rgba;
use crate::geometry::Rect;
use crate::scene::{ColorGlyph, Glyph, Scene};
use crate::staging::KEEP_STAGING_BYTES;
use crate::testing::reference::ReferenceAtlases;

const CLEAR: Rgba = Rgba(0, 0, 0, 255);

/// A step list for `atlas`: the grey variants for `Atlas::Grey`, the colour ones otherwise.
struct Steps(Atlas);

impl Steps {
    fn resize(&self, side: u32) -> TextureUpload {
        match self.0 {
            Atlas::Grey => TextureUpload::Resize(side),
            Atlas::Color => TextureUpload::ColorResize(side),
        }
    }

    fn clear(&self) -> TextureUpload {
        match self.0 {
            Atlas::Grey => TextureUpload::Clear,
            Atlas::Color => TextureUpload::ColorClear,
        }
    }

    /// A region of `w` by `h` texels at `(x, y)` whose bytes count up from `seed`.
    fn region(&self, [x, y, w, h]: [u32; 4], seed: u8) -> TextureUpload {
        let len = w as usize * h as usize * self.0.bytes_per_texel();
        let data = (0..len).map(|i| seed.wrapping_add(i as u8) | 1).collect();
        match self.0 {
            Atlas::Grey => TextureUpload::Region { x, y, w, h, data },
            Atlas::Color => TextureUpload::ColorRegion { x, y, w, h, data },
        }
    }
}

fn texture_of(
    renderer: &Renderer,
    atlas: Atlas,
) -> Retained<objc2::runtime::ProtocolObject<dyn objc2_metal::MTLTexture>> {
    renderer
        .atlas_texture(atlas)
        .expect("the atlas has a texture")
}

/// Whether the atlas texture holds the bytes `expected` says, texel for texel.
fn matches_reference(renderer: &mut Renderer, atlas: Atlas, expected: &ReferenceAtlases) -> bool {
    let texture = texture_of(renderer, atlas);
    let bytes = renderer
        .read_texture(&texture)
        .expect("the texture reads back");
    let (side, reference) = match atlas {
        Atlas::Grey => (expected.grey.side(), &expected.grey),
        Atlas::Color => (expected.color.side(), &expected.color),
    };
    let side = side.expect("the reference has a texture");
    let texel = atlas.bytes_per_texel();
    assert_eq!(bytes.len(), side as usize * side as usize * texel, "size");
    (0..side).all(|y| {
        (0..side).all(|x| {
            let start = (y as usize * side as usize + x as usize) * texel;
            bytes[start..start + texel] == *reference.texel(x, y)
        })
    })
}

#[test]
fn uploads_reach_the_atlas_in_plan_order() {
    for atlas in [Atlas::Grey, Atlas::Color] {
        let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
            return;
        };
        let steps = Steps(atlas);
        let uploads = vec![
            steps.region([0, 0, 1, 1], 9),
            steps.resize(4),
            steps.region([0, 0, 4, 4], 20),
            steps.clear(),
            steps.region([1, 1, 2, 2], 100),
        ];
        let mut reference = ReferenceAtlases::new();
        reference.apply(&uploads);
        renderer
            .draw(&Scene::default(), uploads, CLEAR)
            .expect("the frame draws");
        renderer.read_image().expect("the frame reads back");
        assert!(
            matches_reference(&mut renderer, atlas, &reference),
            "texels"
        );
        // `queue_uploads` drops the steps before the last valid resize, so no warning is raised.
        assert!(renderer.take_warnings().is_empty());
    }
}

/// A region before the atlas's first resize is dropped with a warning. (A region before a resize
/// of the same frame never reaches the plan: `queue_uploads` drops every step before an atlas's
/// last valid resize, on both backends.)
#[test]
fn a_region_before_any_resize_warns() {
    for atlas in [Atlas::Grey, Atlas::Color] {
        let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
            return;
        };
        let uploads = vec![Steps(atlas).region([0, 0, 1, 1], 9)];
        draw_image(&mut renderer, &Scene::default(), uploads, CLEAR);
        assert_eq!(
            renderer.take_warnings(),
            [Warning {
                kind: "AtlasRegionBeforeResize",
                count: 1
            }]
        );
        assert!(renderer.atlas_texture(atlas).is_none());
    }
}

#[test]
fn a_glyph_batch_without_atlas_draws_nothing() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(32))) else {
        return;
    };
    let rect = |x: f32, y: f32| Rect {
        x,
        y,
        w: 8.0,
        h: 8.0,
    };
    let mut scene = Scene::default();
    scene.push_glyph(Glyph {
        bounds: rect(4.0, 4.0),
        uv: rect(0.0, 0.0),
        color: Rgba(255, 255, 255, 255),
    });
    scene.push_color_glyph(ColorGlyph {
        bounds: rect(16.0, 16.0),
        uv: rect(0.0, 0.0),
        opacity: 255,
    });
    let drawn = draw_image(&mut renderer, &scene, Vec::new(), CLEAR);
    let empty = draw_image(&mut renderer, &Scene::default(), Vec::new(), CLEAR);
    assert!(drawn.pixels == empty.pixels, "the clear bytes");
}

#[test]
fn invalid_atlas_steps_change_no_texture() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    let steps = Steps(Atlas::Grey);
    let first = vec![steps.resize(4), steps.region([0, 0, 4, 4], 30)];
    let mut reference = ReferenceAtlases::new();
    reference.apply(&first);
    draw_image(&mut renderer, &Scene::default(), first, CLEAR);
    let before = texture_of(&renderer, Atlas::Grey);
    assert!(renderer.take_warnings().is_empty());
    let refused = vec![
        steps.resize(0),
        steps.resize(MAX_TEXTURE_SIDE_PX + 1),
        steps.region([3, 3, 2, 2], 60),
    ];
    reference.apply(&refused);
    draw_image(&mut renderer, &Scene::default(), refused, CLEAR);
    let after = texture_of(&renderer, Atlas::Grey);
    assert_eq!(
        Retained::as_ptr(&before),
        Retained::as_ptr(&after),
        "same texture"
    );
    assert!(
        matches_reference(&mut renderer, Atlas::Grey, &reference),
        "texels"
    );
    let kinds: Vec<_> = renderer.take_warnings().iter().map(|w| w.kind).collect();
    assert_eq!(kinds.len(), 2);
    assert!(kinds.contains(&"AtlasResizeInvalid"));
    assert!(kinds.contains(&"AtlasRegionInvalid"));
}

#[test]
fn an_empty_scene_still_applies_uploads() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    let region = TextureUpload::Region {
        x: 0,
        y: 0,
        w: 8,
        h: 8,
        data: vec![255; 64],
    };
    let uploads = vec![TextureUpload::Resize(8), region];
    let mut reference = ReferenceAtlases::new();
    reference.apply(&uploads);
    draw_image(&mut renderer, &Scene::default(), uploads, CLEAR);
    let mut scene = Scene::default();
    scene.push_glyph(Glyph {
        bounds: Rect {
            x: 4.0,
            y: 4.0,
            w: 8.0,
            h: 8.0,
        },
        uv: Rect {
            x: 0.0,
            y: 0.0,
            w: 8.0,
            h: 8.0,
        },
        color: Rgba(255, 255, 255, 255),
    });
    let image = draw_image(&mut renderer, &scene, Vec::new(), CLEAR);
    assert!(
        matches_reference(&mut renderer, Atlas::Grey, &reference),
        "texels"
    );
    assert!(image.pixel(8, 8) != [0, 0, 0, 255], "the glyph is drawn");
}

#[test]
fn a_large_upload_reaches_the_atlas() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    let steps = Steps(Atlas::Color);
    let uploads = vec![steps.resize(256), steps.region([0, 0, 256, 256], 7)];
    let bytes = 256 * 256 * 4;
    assert!(bytes > KEEP_STAGING_BYTES);
    let mut reference = ReferenceAtlases::new();
    reference.apply(&uploads);
    draw_image(&mut renderer, &Scene::default(), uploads, CLEAR);
    assert!(
        matches_reference(&mut renderer, Atlas::Color, &reference),
        "texels"
    );
    // The slot after next is the upload's slot again: it wipes the bytes the upload wrote.
    draw_image(&mut renderer, &Scene::default(), Vec::new(), CLEAR);
    let wiped = wiped_by(|| {
        renderer
            .draw(&Scene::default(), Vec::new(), CLEAR)
            .expect("the frame draws");
    });
    assert_eq!(wiped as u64, bytes);
}

/// A resize's new texture is staged, not current, until its command buffer is committed; a frame
/// that is not committed keeps the old texture current.
#[test]
fn an_uncommitted_resize_keeps_the_old_texture() {
    with_gpu(|gpu| {
        let mut atlases = Atlases::new();
        let encode = |atlases: &mut Atlases, side: u32| {
            let uploads = [TextureUpload::Resize(side)];
            let plans = atlases.plans(&uploads);
            let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
            atlases
                .encode_uploads(&gpu.device, &command_buffer, &plans, None)
                .expect("the resize encodes");
        };
        encode(&mut atlases, 4);
        assert!(atlases.texture(Atlas::Grey).is_none(), "not current yet");
        assert_eq!(atlases.views()[0].as_ref().map(|view| view.side), Some(4));
        atlases.commit_staged(0, &mut Released::new(Vec::new()));
        let old = atlases
            .texture(Atlas::Grey)
            .expect("current after the commit");
        encode(&mut atlases, 8);
        assert_eq!(atlases.views()[0].as_ref().map(|view| view.side), Some(8));
        atlases.discard_staged();
        let kept = atlases.texture(Atlas::Grey).expect("still current");
        assert_eq!(
            Retained::as_ptr(&old),
            Retained::as_ptr(&kept),
            "the old texture"
        );
        assert_eq!(atlases.views()[0].as_ref().map(|view| view.side), Some(4));
    });
}

/// A grow sends the old square alone: every texel beside it is zero, though the new texture's
/// memory was not (a test build fills it with ones first), and glyphs over the square win.
#[test]
fn a_grown_texture_is_zero_beside_the_old_square() {
    for atlas in [Atlas::Grey, Atlas::Color] {
        let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
            return;
        };
        let steps = Steps(atlas);
        let mut reference = ReferenceAtlases::new();
        let first = vec![steps.resize(8), steps.region([1, 1, 3, 3], 40)];
        let grown = vec![
            steps.resize(16),
            steps.region([0, 0, 8, 8], 90),
            steps.region([2, 2, 3, 3], 10),
            steps.region([5, 2, 6, 3], 50),
            steps.region([4, 3, 2, 2], 170),
        ];
        for uploads in [first, grown] {
            reference.apply(&uploads);
            draw_image(&mut renderer, &Scene::default(), uploads, CLEAR);
            assert!(
                matches_reference(&mut renderer, atlas, &reference),
                "texels"
            );
        }
    }
}
