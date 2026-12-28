mod atlas_wipe;
mod backend;
mod deadline;
mod device;
mod fuzz;
mod glass;
mod glass_limits;
mod glass_pass;
mod glass_photo;
mod heap;
mod kinds;
mod layer;
mod msl;
mod owed;
mod pictures;
mod pipelines;
mod report;
pub(crate) mod slots;
mod staging;
mod uploads;
mod wipe;

use std::mem::{offset_of, size_of};
use std::ptr::NonNull;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLOrigin,
    MTLPixelFormat, MTLRegion, MTLResource, MTLSize, MTLStorageMode, MTLTexture,
};

use super::device::{Gpu, SharedBuffer};
use super::encode::PushBlock;
use super::flow::BufferState;
use super::output::Output;
use super::render_core::FIRST_RINGS_BYTES;
use super::{
    MAX_TEXTURE_SIDE_PX, METAL_ALLOCATION_FAILED, METAL_WAIT_TIMED_OUT, Renderer, SKIP_VARIABLE,
    Slot, Until, skip_missing_device, skips_metal, wait_for_slot,
};
use crate::backend::{Atlas, RenderError, TextureUpload};
use crate::color::Rgba;
use crate::cost::{ClipRouting, FrameCost};
use crate::damage::FrameFacts;
use crate::draw_plan::GlassForm;
use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
use crate::geometry::{Rect, Size};
pub(super) use crate::glass_scenes::{atlas_uploads, every_kind_scene};
use crate::instances::{QuadInstance, ShadowInstance};
use crate::picture_plan::PictureStamps;
use crate::pipelines::PUSH_CONSTANT_BYTES;
use crate::scene::{Quad, Scene};
use crate::testing::instances;
use crate::testing::reference::shaders::shadow_vs_main;
use crate::testing::reference::{Image, ReferenceAtlases, render};

/// Panics on every error but a missing device that `value` allows to skip.
fn device_or_skip<T>(value: Option<&str>, made: Result<T, RenderError>) -> Option<T> {
    skip_missing_device(value, made).unwrap_or_else(|error| panic!("{error:?}"))
}

/// `None` when there is no Metal device and [`SKIP_VARIABLE`] allows to skip. A device test then
/// returns.
pub(super) fn metal_or_skip<T>(make: impl FnOnce() -> Result<T, RenderError>) -> Option<T> {
    device_or_skip(std::env::var(SKIP_VARIABLE).ok().as_deref(), make())
}

/// Runs `test` with a Metal device inside an autorelease pool, for tests that need no renderer.
pub(super) fn with_gpu(test: impl FnOnce(&Gpu)) {
    autoreleasepool(|_| {
        let Some(gpu) = metal_or_skip(Gpu::new) else {
            return;
        };
        test(&gpu);
    });
}

thread_local! {
    static SHORTENED_WAIT_MS: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

pub(super) fn shortened_wait_ms() -> Option<u64> {
    SHORTENED_WAIT_MS.with(std::cell::Cell::get)
}

/// Runs `f` with every slot wait on this thread cut to 20 ms, for a test that makes a slot late by
/// hand. No real frame may be waited for in it.
pub(crate) fn with_short_waits<T>(f: impl FnOnce() -> T) -> T {
    SHORTENED_WAIT_MS.with(|wait| wait.set(Some(20)));
    let result = f();
    SHORTENED_WAIT_MS.with(|wait| wait.set(None));
    result
}

thread_local! {
    static TOLD_STATE: std::cell::Cell<Option<BufferState>> = const { std::cell::Cell::new(None) };
}

pub(super) fn told_state() -> Option<BufferState> {
    TOLD_STATE.with(std::cell::Cell::get)
}

/// Runs `f` with every command buffer's status on this thread read as `state`, for a failure or a
/// hang that a healthy GPU does not give. The buffers still run.
pub(super) fn with_told_state<T>(state: BufferState, f: impl FnOnce() -> T) -> T {
    TOLD_STATE.with(|told| told.set(Some(state)));
    let result = f();
    TOLD_STATE.with(|told| told.set(None));
    result
}

#[test]
fn only_the_exact_skip_value_skips_metal() {
    assert!(skips_metal(Some("skip")));
    for value in [None, Some(""), Some("0"), Some("SKIP"), Some("skip ")] {
        assert!(!skips_metal(value));
    }
}

#[test]
fn a_missing_device_skips_only_on_request() {
    let missing = || Err::<u8, _>(RenderError::Unsupported("metal"));
    assert_eq!(device_or_skip(Some("skip"), missing()), None);
    assert_eq!(device_or_skip(Some("skip"), Ok(7)), Some(7));
    assert_eq!(device_or_skip(None, Ok(7)), Some(7));
    for value in [None, Some("0"), Some("SKIP")] {
        let panicked = std::panic::catch_unwind(|| device_or_skip(value, missing()));
        let payload = panicked.expect_err("a missing device fails the test");
        let message = payload
            .downcast_ref::<String>()
            .expect("the panic holds the error text");
        assert!(message.contains("Unsupported(\"metal\")"));
    }
}

#[test]
fn another_error_never_skips() {
    let refused = std::panic::catch_unwind(|| {
        device_or_skip(Some("skip"), Err::<u8, _>(RenderError::Device(-4)))
    });
    assert!(refused.is_err());
}

pub(super) fn draw_image(
    renderer: &mut Renderer,
    scene: &Scene,
    uploads: Vec<TextureUpload>,
    clear: Rgba,
) -> Image {
    renderer
        .draw(scene, uploads, clear)
        .expect("the frame draws");
    renderer.read_image().expect("the frame reads back")
}

/// The largest channel difference to the CPU reference that Metal may show, on any number of
/// pixels. `MAX_DEVICE_CHANNEL_DELTA` in `identity/mod.rs` compares one GPU with itself and is
/// another bound. `MAX_METAL_CHANNEL_DELTA` in `framebind-gallery` must have the same value.
pub(crate) const MAX_METAL_CHANNEL_DELTA: u8 = 4;

/// How many pixels are beyond the bound, and the largest channel difference.
fn metal_excess(reference: &Image, image: &Image) -> (u64, u8) {
    assert_eq!(
        (reference.width, reference.height),
        (image.width, image.height),
        "the images are of different sizes"
    );
    let counts = level_counts(&reference.pixels, &image.pixels);
    (counts.above_bound, counts.largest)
}

/// Panics when `scene` on a fresh renderer is beyond the bound. The message has counts only, never
/// a pixel.
pub(crate) fn assert_within_metal_bound(
    name: &str,
    scene: &Scene,
    uploads: Vec<TextureUpload>,
    clear: Rgba,
    surface: Size,
) {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface)) else {
        return;
    };
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&uploads);
    let reference = render(scene, clear, surface, &atlases).image;
    let image = draw_image(&mut renderer, scene, uploads, clear);
    let (above, largest) = metal_excess(&reference, &image);
    assert!(
        above == 0,
        "{name}: {above} pixels differ by more than {MAX_METAL_CHANNEL_DELTA} levels, the largest difference is {largest}"
    );
}

#[test]
fn the_metal_bound_counts_pixels_above_it() {
    let reference = Image::filled(surface(4), [100, 100, 100, 100]);
    let mut image = reference.clone();
    assert_eq!(metal_excess(&reference, &image), (0, 0));
    for (x, channel) in [(0, 0), (1, 1), (2, 2), (3, 3)] {
        image.pixel_mut(x, 0)[channel] += MAX_METAL_CHANNEL_DELTA;
    }
    assert_eq!(
        metal_excess(&reference, &image),
        (0, MAX_METAL_CHANNEL_DELTA)
    );
    image.pixel_mut(0, 1)[0] += MAX_METAL_CHANNEL_DELTA + 1;
    image.pixel_mut(1, 1)[2] -= MAX_METAL_CHANNEL_DELTA + 3;
    assert_eq!(
        metal_excess(&reference, &image),
        (2, MAX_METAL_CHANNEL_DELTA + 3)
    );
}

#[test]
fn unequal_images_are_refused_not_compared_in_part() {
    let long = [0u8; 64];
    let short = [0u8; 32];
    assert_eq!(level_counts(&long, &long).largest, 0);
    for (reference, image) in [(&long[..], &short[..]), (&short[..], &long[..])] {
        assert!(std::panic::catch_unwind(|| level_counts(reference, image)).is_err());
    }
    // A length that is not whole pixels would leave bytes out of the comparison.
    assert!(std::panic::catch_unwind(|| level_counts(&long[..6], &long[..6])).is_err());
    let square = Image::filled(surface(4), [0; 4]);
    let wide = Image::filled(Size { w: 8, h: 2 }, [0; 4]);
    assert!(std::panic::catch_unwind(|| metal_excess(&square, &wide)).is_err());
}

// The Vulkan backend is not built for iOS and Mac Catalyst, so only macOS can compare the two.
#[cfg(not(target_os = "ios"))]
#[test]
fn the_metal_timeout_equals_the_vulkan_timeout() {
    assert_eq!(
        super::WAIT_TIMEOUT_MS * 1_000_000,
        crate::vulkan::WAIT_TIMEOUT_NS
    );
}

#[test]
fn the_push_block_is_48_bytes() {
    assert_eq!(PUSH_CONSTANT_BYTES, 48);
    assert_eq!(size_of::<PushBlock>(), PUSH_CONSTANT_BYTES as usize);
    assert_eq!(offset_of!(PushBlock, atlas_size), 8);
    assert_eq!(offset_of!(PushBlock, sequence_base), 16);
    assert_eq!(offset_of!(PushBlock, surface_origin), 32);
    assert_eq!(offset_of!(PushBlock, reserved_end), 40);
}

#[test]
fn an_unusable_surface_size_is_refused() {
    for (w, h) in [(0, 64), (64, 0), (MAX_TEXTURE_SIDE_PX + 1, 1)] {
        let refused = Renderer::new(Size { w, h });
        assert!(matches!(
            refused,
            Err(RenderError::Device(METAL_ALLOCATION_FAILED))
        ));
    }
}

/// The clear colour of the tests that draw over a colour of their own choosing.
pub(crate) const CLEAR: Rgba = Rgba(30, 60, 90, 255);

pub(crate) fn surface(side: u32) -> Size {
    Size { w: side, h: side }
}

pub(crate) fn quad(x: f32, y: f32, w: f32, h: f32, fill: Rgba) -> Quad {
    Quad {
        bounds: Rect { x, y, w, h },
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    }
}

#[test]
fn frames_use_both_slots_in_turn() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(8))) else {
        return;
    };
    let scene = Scene::default();
    for (count, clear) in [
        Rgba(255, 0, 0, 255),
        Rgba(0, 255, 0, 255),
        Rgba(0, 0, 255, 255),
    ]
    .into_iter()
    .enumerate()
    {
        let image = draw_image(&mut renderer, &scene, Vec::new(), clear);
        assert!(
            image.pixel(4, 4) == [clear.0, clear.1, clear.2, 255],
            "the clear"
        );
        assert_eq!(renderer.committed_frames(), count as u64 + 1);
    }
    assert!(renderer.take_warnings().is_empty());
}

#[test]
fn reading_before_a_frame_is_refused() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(8))) else {
        return;
    };
    assert!(matches!(
        renderer.read_image(),
        Err(RenderError::Unsupported(_))
    ));
}

#[test]
fn a_dropped_renderer_wipes_its_buffers() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(16))) else {
        return;
    };
    draw_image(
        &mut renderer,
        &Scene::default(),
        Vec::new(),
        Rgba(0, 0, 0, 255),
    );
    let wiped = crate::backend::wiped_by(move || drop(renderer));
    assert_eq!(wiped as u64, FIRST_RINGS_BYTES + 4 * 16 * 16);
}

/// The cost of `scene` as Metal draws it, with the surfaces the glass plan places priced as glass.
pub(super) fn cost_with_glass(scene: &Scene, size: Size) -> FrameCost {
    let facts = FrameFacts {
        surface: size,
        clear: CLEAR,
        atlas_uploaded: false,
    };
    let mut plan = GlassPlan::new();
    plan.make(
        (scene, &PictureStamps::ALL),
        facts,
        &mut BackdropKeys::new(),
    );
    scene.cost_routed(size, ClipRouting::FragmentTest, GlassForm::Pass(&plan))
}

fn quad_is_non_finite(quad: &QuadInstance) -> bool {
    [quad.bounds, quad.radii, quad.fill, quad.border, quad.clip]
        .iter()
        .flatten()
        .chain([&quad.border_width])
        .any(|value| !value.is_finite())
}

fn plain_quad(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    }
}

#[derive(Clone, Copy, Default)]
struct LevelCounts {
    at_least_1: u64,
    at_least_2: u64,
    /// Pixels beyond `MAX_METAL_CHANNEL_DELTA`.
    above_bound: u64,
    largest: u8,
}

/// Both images must be whole pixels of the same length.
fn level_counts(reference: &[u8], image: &[u8]) -> LevelCounts {
    assert_eq!(
        reference.len(),
        image.len(),
        "the images are of different lengths"
    );
    assert_eq!(reference.len() % 4, 0, "the images are not whole pixels");
    let mut counts = LevelCounts::default();
    let (reference, image) = (reference.as_chunks::<4>().0, image.as_chunks::<4>().0);
    for (a, b) in reference.iter().zip(image) {
        let delta = (0..4).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0);
        counts.at_least_1 += u64::from(delta >= 1);
        counts.at_least_2 += u64::from(delta >= 2);
        counts.above_bound += u64::from(delta > MAX_METAL_CHANNEL_DELTA);
        counts.largest = counts.largest.max(delta);
    }
    counts
}

/// Whether `value` lies within 1/256 px of a pixel-centre line.
fn near_centre_line(value: f32) -> bool {
    let offset = (value - 0.5) - (value - 0.5).round();
    offset.abs() <= 1.0 / 256.0
}

/// Whether an edge of `[x, y, w, h]` is near a centre line.
fn rect_has_tie([x, y, w, h]: [f32; 4]) -> bool {
    [x, x + w, y, y + h].into_iter().any(near_centre_line)
}

/// Whether a drawn edge of `scene` lies within 1/256 px of a pixel-centre line, where the coverage
/// steps. A shadow is drawn 3 sigma larger on each side, and only that edge counts, as its own
/// rectangle is a smooth ramp. Lines are not checked.
fn has_edge_tie(scene: &Scene) -> bool {
    let data = instances(scene);
    let shadow_tie = |shadow: &ShadowInstance| {
        let drawn = shadow_vs_main(shadow);
        rect_has_tie([drawn.x, drawn.y, drawn.w, drawn.h])
    };
    data.quads.iter().any(|i| rect_has_tie(i.bounds))
        || data.shadows.iter().any(shadow_tie)
        || data.glyphs.iter().any(|i| rect_has_tie(i.bounds))
        || data.color_glyphs.iter().any(|i| rect_has_tie(i.bounds))
}

fn has_non_finite(scene: &Scene) -> bool {
    let data = instances(scene);
    let bad = |values: &[f32]| values.iter().any(|v| !v.is_finite());
    data.quads.iter().any(quad_is_non_finite)
        || data
            .shadows
            .iter()
            .any(|s| bad(&s.bounds) || bad(&s.color) || bad(&s.clip) || bad(&[s.radius, s.blur]))
        || data
            .lines
            .iter()
            .any(|l| bad(&l.points) || bad(&l.color) || bad(&l.clip) || bad(&[l.half_width]))
        || data
            .glyphs
            .iter()
            .any(|g| bad(&g.bounds) || bad(&g.uv) || bad(&g.color) || bad(&g.clip))
        || data
            .color_glyphs
            .iter()
            .any(|g| bad(&g.bounds) || bad(&g.uv) || bad(&g.clip) || bad(&[g.opacity]))
}

/// All 256 greys, then every channel at steps of 17.
fn bias_colours() -> (Vec<Rgba>, Vec<Rgba>) {
    let greys = (0..=255u8).map(|g| Rgba(g, g, g, 255)).collect();
    let levels: Vec<u8> = (0..=255u8).step_by(17).collect();
    let mut mid_tones = Vec::new();
    for &r in &levels {
        for &g in &levels {
            for &b in &levels {
                mid_tones.push(Rgba(r, g, b, 255));
            }
        }
    }
    (greys, mid_tones)
}

fn whole_pixel_quad(fill: Rgba) -> Scene {
    let mut scene = Scene::default();
    let bounds = Rect {
        x: 8.0,
        y: 8.0,
        w: 32.0,
        h: 32.0,
    };
    scene.push_quad(plain_quad(bounds, fill));
    scene
}

/// A frame with a draw and no fragment.
fn quad_off_surface() -> Scene {
    let mut scene = Scene::default();
    let bounds = Rect {
        x: 1000.0,
        y: 1000.0,
        w: 8.0,
        h: 8.0,
    };
    scene.push_quad(plain_quad(bounds, Rgba(1, 2, 3, 255)));
    scene
}

/// The texels of a glyph atlas, read by the CPU. No frame that uses it may still run.
pub(super) fn texels_of(texture: &ProtocolObject<dyn MTLTexture>) -> Vec<u8> {
    let (width, height) = (texture.width(), texture.height());
    let row_bytes = match texture.pixelFormat() {
        MTLPixelFormat::R8Unorm => width,
        _ => width * 4,
    };
    assert_eq!(texture.storageMode(), MTLStorageMode::Shared);
    let mut texels = vec![0_u8; row_bytes * height];
    let region = MTLRegion {
        origin: MTLOrigin { x: 0, y: 0, z: 0 },
        size: MTLSize {
            width,
            height,
            depth: 1,
        },
    };
    let bytes = NonNull::from(texels.as_mut_slice()).cast();
    // SAFETY: `texels` has room for `height` rows of `row_bytes` bytes, and the texture is in
    // shared storage.
    unsafe { texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(bytes, row_bytes, region, 0) };
    texels
}

/// Whether [`texels_of`] a glyph atlas has a byte that is not zero.
pub(super) fn holds_pixels(texture: &ProtocolObject<dyn MTLTexture>) -> bool {
    texels_of(texture).iter().any(|byte| *byte != 0)
}

impl<O: Output> Renderer<O> {
    /// Drops the renderer as if the wait for the GPU had failed.
    pub(crate) fn drop_after_failed_wait(mut self) {
        // SAFETY: nothing is said to be idle or cleared, and `self` is not used afterwards.
        unsafe { self.release(false, false) };
    }

    /// Drops the renderer as if the clear of its textures had failed on an idle GPU.
    pub(crate) fn drop_after_failed_clear(mut self) {
        let idle = self.end_frames();
        // SAFETY: `idle` comes from the waits on every slot, and `self` is not used afterwards.
        unsafe { self.release(idle, false) };
    }
}

impl Renderer {
    pub(crate) fn target_texture(&self) -> Retained<ProtocolObject<dyn MTLTexture>> {
        self.output.texture_handle()
    }

    pub(crate) fn atlas_texture(
        &self,
        atlas: Atlas,
    ) -> Option<Retained<ProtocolObject<dyn MTLTexture>>> {
        self.core.atlases.texture(atlas)
    }

    /// The bytes of `texture`, top row first, with no padding.
    pub(crate) fn read_texture(
        &mut self,
        texture: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<Vec<u8>, RenderError> {
        autoreleasepool(|_| self.read_texture_bytes(texture))
    }

    fn read_texture_bytes(
        &mut self,
        texture: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<Vec<u8>, RenderError> {
        let texel = match texture.pixelFormat() {
            MTLPixelFormat::R8Unorm => 1,
            _ => 4,
        };
        let (width, height) = (texture.width(), texture.height());
        let buffer = SharedBuffer::new(&self.core.gpu.device, (width * height * texel) as u64)?;
        let copied = autoreleasepool(|_| -> Result<Slot, RenderError> {
            let command_buffer = self
                .core
                .gpu
                .queue
                .commandBuffer()
                .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
            let blit = command_buffer
                .blitCommandEncoder()
                .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
            // SAFETY: the region is the whole texture, and the buffer holds `width * height *
            // texel` bytes with these strides. The command buffer retains both.
            unsafe {
                blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                    texture,
                    0,
                    0,
                    MTLOrigin { x: 0, y: 0, z: 0 },
                    MTLSize { width, height, depth: 1 },
                    buffer.buffer(),
                    0,
                    width * texel,
                    width * height * texel,
                );
            }
            blit.endEncoding();
            let value = self.core.next_value;
            self.core.next_value += 1;
            command_buffer.encodeSignalEvent_value(self.core.gpu.event.as_ref(), value);
            command_buffer.commit();
            Ok(Slot {
                value,
                buffer: Some(command_buffer),
                glass: None,
            })
        })?;
        if !wait_for_slot(&self.core.gpu, &copied, Until::Signalled)? {
            // The copy may still write the buffer.
            buffer.leak();
            return Err(RenderError::Device(METAL_WAIT_TIMED_OUT));
        }
        // SAFETY: `wait_for_slot` saw the copy done, and nothing else writes this buffer.
        Ok(unsafe { buffer.bytes() }.to_vec())
    }
}
