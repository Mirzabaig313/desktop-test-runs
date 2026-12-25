//! The glass blur on Metal against the CPU reference: three fixtures, each blurred at the plans
//! of the three glass tiers, at two shallower plans and at no blur, held to the Metal bound and
//! to the blur's own tighter bound; the first level as the GPU stores it; and the sizes the
//! targets refuse. The fixture is one place of a target whose sides are larger, so the taps' clamp to
//! the place is tested too. The whole pass is in `glass_pass.rs`.

use std::time::Instant;

use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder,
    MTLCommandQueue, MTLOrigin, MTLPixelFormat, MTLSamplerState, MTLSize, MTLTexture,
};

use super::super::device::{Gpu, SharedBuffer};
use super::super::glass::{BlurPass, GlassPipelines, LayerTarget};
use super::super::pipelines::Pipelines;
use super::super::{MAX_TEXTURE_SIDE_PX, METAL_ALLOCATION_FAILED};
use super::{MAX_METAL_CHANNEL_DELTA, level_counts, with_gpu};
use crate::backend::RenderError;
use crate::clip::PixelRect;
use crate::geometry::Size;
use crate::glass::{LevelPlan, level_plan, level_size};
use crate::test_support::painted;
use crate::testing::reference::Image;
use crate::testing::reference::glass::{blur, first_level};

/// The bytes of one pixel of an `RGBA8Unorm_sRGB` texture.
const BYTES_PER_PIXEL: usize = 4;

/// The three fixtures, each of an odd, non-square size: a 2 px checker of two saturated
/// colours, a 1 px line grid on a dark ground, and a photo-like picture (smooth ramps with a
/// ripple and a few hard edges) with no mirror or transpose symmetry, so a flipped or shifted
/// pass cannot match.
fn fixtures() -> [(&'static str, Image); 3] {
    let checker = painted(Size { w: 317, h: 229 }, |x, y| {
        if (x / 2 + y / 2) % 2 == 0 {
            [236, 48, 30, 255]
        } else {
            [18, 70, 214, 255]
        }
    });
    let grid = painted(Size { w: 263, h: 301 }, |x, y| {
        if x % 5 == 0 || y % 7 == 0 {
            [250, 250, 240, 255]
        } else {
            [12, 14, 20, 255]
        }
    });
    let photo = painted(Size { w: 341, h: 187 }, |x, y| {
        let (fx, fy) = (x as f32 / 341.0, y as f32 / 187.0);
        let ripple = ((fx * 23.0).sin() * (fy * 9.0 + fx * 3.0).cos() + 1.0) * 0.5;
        let edge = if (x * 3 + y * 5) % 97 < 9 { 0.6 } else { 0.0 };
        let r = (fx * fx * 0.8 + ripple * 0.2 + edge).min(1.0);
        let g = (fy * 0.7 + (1.0 - fx) * 0.2 + ripple * 0.1).min(1.0);
        let b = ((1.0 - fy) * fx * 0.9 + edge * 0.4).min(1.0);
        [r, g, b]
            .map(|v| (v * 255.0).round() as u8)
            .into_iter()
            .chain([255])
            .collect::<Vec<_>>()
            .try_into()
            .expect("four channels")
    });
    [("checker", checker), ("grid", grid), ("photo", photo)]
}

/// The tiers' sigmas at half size (12, 22 and 28 dp at 2x and 3x), then two that take the
/// shallower plans, of two and three levels, and one below `MIN_BLUR_SIGMA_HALF_PX`: no blur,
/// the plan of one level, which leaves the source as it is.
const SIGMAS_HALF_PX: [f32; 9] = [12.0, 18.0, 22.0, 33.0, 28.0, 42.0, 3.0, 8.0, 0.5];

/// The most levels a channel of the blur may differ from the reference on this Mac: the
/// largest measured on 2026-12-14 was 1 (checker, grid) and 2 (photo). It is tighter than
/// `MAX_METAL_CHANNEL_DELTA`, the bound of every scene, because each pass's rounding is about
/// half a level and the blur averages it: a tap in the wrong place or a wrong weight shows as a
/// larger difference that the scene bound of 4 can still let through. It has no headroom over the
/// photo's 2: it is calibrated on this Mac's GPU (Apple9), and a GPU that rounds the sRGB encode
/// or the bilinear weights differently may read 3. Raise it to 3 only with that GPU's measured
/// lines; at 3 the photo still fails the half-texel offset error on every plan (6 to 35).
const MAX_BLUR_CHANNEL_DELTA: u8 = 2;

/// The GPU's half of a blur: the passes and the sampler they read with.
struct MetalBlur<'a> {
    gpu: &'a Gpu,
    pipelines: GlassPipelines,
    sampler: &'a ProtocolObject<dyn MTLSamplerState>,
}

/// `image` blurred on the GPU by `plan` in `target`, with `level` read back: 0 is the blurred image, a
/// lower level what the blur leaves there.
fn blur_on_metal(
    metal: &MetalBlur<'_>,
    target: &LayerTarget,
    image: &Image,
    plan: LevelPlan,
    level: u8,
) -> Image {
    let gpu = metal.gpu;
    let size = size_of_image(image);
    let read = level_size(size, level);
    let bytes = image.pixels.len() as u64;
    let mut upload = SharedBuffer::new(&gpu.device, bytes).expect("the upload buffer");
    let readback = SharedBuffer::new(&gpu.device, bytes).expect("the readback buffer");
    // SAFETY: the buffer was just made, and no command buffer uses it.
    unsafe { upload.write(0, &image.pixels) };
    let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
    copy_buffer_to_texture(&command_buffer, &upload, target.level(0), size);
    let place = PixelRect {
        x: 0,
        y: 0,
        w: size.w,
        h: size.h,
    };
    for (pass, source) in plan.passes() {
        // One surface: only the pass up from its deepest level finds pixels it must keep, and that
        // level is the one it reads, so no pass keeps any.
        let blur = BlurPass::begin(
            &command_buffer,
            (&metal.pipelines, metal.sampler),
            target,
            (pass, source, false),
        )
        .expect("the pass encodes");
        blur.draw(place, plan.offset_texels());
    }
    copy_texture_to_buffer(&command_buffer, target.level(level), &readback, read);
    command_buffer.commit();
    command_buffer.waitUntilCompleted();
    assert_eq!(command_buffer.status(), MTLCommandBufferStatus::Completed);
    // SAFETY: the command buffer that wrote the buffer has completed, and no other uses it.
    let pixels = unsafe { readback.bytes() }[..image_bytes(read)].to_vec();
    Image {
        width: read.w,
        height: read.h,
        pixels,
    }
}

/// A target for a place of `size`.
fn target_for(gpu: &Gpu, size: Size) -> LayerTarget {
    LayerTarget::new(&gpu.device, size, None, Instant::now()).expect("the target")
}

fn image_bytes(size: Size) -> usize {
    BYTES_PER_PIXEL * size.w as usize * size.h as usize
}

/// The blur's passes and the renderer's linear sampler on `gpu`, handed to `test`.
fn with_metal_blur(gpu: &Gpu, test: impl FnOnce(&MetalBlur<'_>)) {
    let pipelines = Pipelines::new(&gpu.device, MTLPixelFormat::RGBA8Unorm_sRGB)
        .expect("the renderer's pipelines and samplers");
    let metal = MetalBlur {
        gpu,
        pipelines: GlassPipelines::new(&gpu.device, MTLPixelFormat::RGBA8Unorm_sRGB)
            .expect("the glass pipelines compile"),
        sampler: pipelines.linear(),
    };
    test(&metal);
}

fn size_of_image(image: &Image) -> Size {
    Size {
        w: image.width,
        h: image.height,
    }
}

fn whole(size: Size) -> MTLSize {
    MTLSize {
        width: size.w as usize,
        height: size.h as usize,
        depth: 1,
    }
}

fn copy_buffer_to_texture(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    buffer: &SharedBuffer,
    texture: &ProtocolObject<dyn MTLTexture>,
    size: Size,
) {
    let blit = command_buffer.blitCommandEncoder().expect("a blit encoder");
    let row_bytes = BYTES_PER_PIXEL * size.w as usize;
    // SAFETY: the buffer holds `row_bytes * h` bytes (made from the image of `size`), and the
    // texture is at least `size` (the targets were made for it); both outlive the command buffer,
    // which the test waits on.
    unsafe {
        blit.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
            buffer.buffer(),
            0,
            row_bytes,
            row_bytes * size.h as usize,
            whole(size),
            texture,
            0,
            0,
            MTLOrigin { x: 0, y: 0, z: 0 },
        );
    }
    blit.endEncoding();
}

fn copy_texture_to_buffer(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    texture: &ProtocolObject<dyn MTLTexture>,
    buffer: &SharedBuffer,
    size: Size,
) {
    let blit = command_buffer.blitCommandEncoder().expect("a blit encoder");
    let row_bytes = BYTES_PER_PIXEL * size.w as usize;
    // SAFETY: as `copy_buffer_to_texture`, the other way: the region lies inside the texture and
    // the buffer holds every byte written.
    unsafe {
        blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
            texture,
            0,
            0,
            MTLOrigin { x: 0, y: 0, z: 0 },
            whole(size),
            buffer.buffer(),
            0,
            row_bytes,
            row_bytes * size.h as usize,
        );
    }
    blit.endEncoding();
}

/// One fixture blurred by every plan of [`SIGMAS_HALF_PX`]: the lines it prints, and those of
/// them past the Metal bound and past the blur's own bound.
fn compare_fixture(metal: &MetalBlur<'_>, name: &str, image: &Image) -> (Vec<String>, Vec<String>) {
    let size = size_of_image(image);
    let target = target_for(metal.gpu, size);
    let (mut over_metal, mut over_blur) = (Vec::new(), Vec::new());
    for sigma in SIGMAS_HALF_PX {
        let plan = level_plan(sigma);
        let blurred = blur_on_metal(metal, &target, image, plan, 0);
        if plan == LevelPlan::NONE {
            assert!(
                blurred == *image,
                "{name}: no blur does not keep the source"
            );
        }
        let counts = level_counts(&blur(image, plan).pixels, &blurred.pixels);
        let line = format!(
            "metal glass | {name} | levels={} offset_halves={} | px={} d1={} d2={} above={} largest={}",
            plan.levels(),
            plan.offset_halves(),
            u64::from(size.w) * u64::from(size.h),
            counts.at_least_1,
            counts.at_least_2,
            counts.above_bound,
            counts.largest
        );
        println!("{line}");
        if counts.above_bound > 0 {
            over_metal.push(line.clone());
        }
        if counts.largest > MAX_BLUR_CHANNEL_DELTA {
            over_blur.push(line);
        }
    }
    (over_metal, over_blur)
}

#[test]
fn blur_matches_reference_on_fixtures() {
    with_gpu(|gpu| {
        with_metal_blur(gpu, |metal| {
            let (mut over_metal, mut over_blur) = (Vec::new(), Vec::new());
            for (name, image) in fixtures() {
                let (metal_lines, blur_lines) = compare_fixture(metal, name, &image);
                over_metal.extend(metal_lines);
                over_blur.extend(blur_lines);
            }
            assert!(
                over_metal.is_empty(),
                "pixels differ by more than {MAX_METAL_CHANNEL_DELTA} levels:\n{}",
                over_metal.join("\n")
            );
            assert!(
                over_blur.is_empty(),
                "the blur differs by more than {MAX_BLUR_CHANNEL_DELTA} levels:\n{}",
                over_blur.join("\n")
            );
        });
    });
}

#[test]
fn first_level_matches_reference_within_one() {
    with_gpu(|gpu| {
        with_metal_blur(gpu, |metal| {
            for (name, image) in fixtures() {
                let target = target_for(gpu, size_of_image(&image));
                // Two levels: after the up pass, level 1 still holds what the down pass wrote.
                let plan = level_plan(3.0);
                assert_eq!(plan.levels(), 2);
                let stored = blur_on_metal(metal, &target, &image, plan, 1);
                let counts = level_counts(&first_level(&image, plan).pixels, &stored.pixels);
                assert!(
                    counts.largest <= 1,
                    "{name}: level 1 differs by up to {} levels, {} pixels by 2 or more",
                    counts.largest,
                    counts.at_least_2
                );
            }
        });
    });
}

#[test]
fn targets_refuse_unusable_sides() {
    with_gpu(|gpu| {
        for (w, h) in [
            (0, 8),
            (8, 0),
            (MAX_TEXTURE_SIDE_PX + 1, 8),
            (8, MAX_TEXTURE_SIDE_PX + 1),
        ] {
            let made = LayerTarget::new(&gpu.device, Size { w, h }, None, Instant::now());
            assert!(
                matches!(made, Err(RenderError::Device(METAL_ALLOCATION_FAILED))),
                "{w} x {h} is not refused"
            );
        }
        let one = target_for(gpu, Size { w: 1, h: 1 });
        assert_eq!(one.size(), Size { w: 128, h: 128 });
    });
}

#[test]
fn a_larger_target_keeps_the_longer_sides() {
    with_gpu(|gpu| {
        let wide = target_for(gpu, Size { w: 300, h: 40 });
        assert_eq!(wide.size(), Size { w: 384, h: 128 });
        let tall = Size { w: 20, h: 200 };
        let both = LayerTarget::new(&gpu.device, tall, Some(&wide), Instant::now());
        assert_eq!(both.expect("the target").size(), Size { w: 384, h: 256 });
    });
}

#[test]
fn each_level_is_half_the_one_above() {
    with_gpu(|gpu| {
        let target = target_for(gpu, Size { w: 300, h: 40 });
        for level in 0..4 {
            let texture = target.level(level);
            let size = (texture.width(), texture.height());
            assert_eq!(size, (384 >> level, 128 >> level), "level {level}");
        }
    });
}
