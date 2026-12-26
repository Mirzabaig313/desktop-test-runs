mod backend;
mod device;
mod fuzz;
mod glass;
mod glass_limits;
mod glass_pass;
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

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLOrigin,
    MTLPixelFormat, MTLSize, MTLTexture,
};

use super::device::{Gpu, SharedBuffer};
use super::encode::PushBlock;
use super::flow::BufferState;
use super::output::Output;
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
use crate::frame::RING_BYTES;
use crate::geometry::{Rect, Size};
use crate::instances::{QuadInstance, ShadowInstance};
use crate::pipelines::PUSH_CONSTANT_BYTES;
use crate::scene::{ColorGlyph, Glyph, Line, Quad, Scene, Shadow};
use crate::testing::instances;
use crate::testing::reference::shaders::shadow_vs_main;
use crate::testing::reference::{Image, ReferenceAtlases, render};

/// `made` when it is `Ok`; `None` when there is no Metal device and `value` asks to skip; a
/// panic holding the error otherwise, so a machine without a device fails every device test.
fn device_or_skip<T>(value: Option<&str>, made: Result<T, RenderError>) -> Option<T> {
    skip_missing_device(value, made).unwrap_or_else(|error| panic!("{error:?}"))
}

/// What `make` builds on this machine, or `None` when [`SKIP_VARIABLE`] is `skip` and there is no
/// Metal device. A device test starts with it and returns on `None`.
pub(super) fn metal_or_skip<T>(make: impl FnOnce() -> Result<T, RenderError>) -> Option<T> {
    device_or_skip(std::env::var(SKIP_VARIABLE).ok().as_deref(), make())
}

/// Runs `test` with a Metal device, which is made and dropped inside an autorelease pool as the
/// renderer's own calls are, or returns at once when [`SKIP_VARIABLE`] skips a machine without a
/// device. For tests that call Metal without a renderer.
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

/// The wait a test shortened on this thread, if one is running under [`with_short_waits`].
pub(super) fn shortened_wait_ms() -> Option<u64> {
    SHORTENED_WAIT_MS.with(std::cell::Cell::get)
}

/// Runs `f` with every slot wait on this thread ending after 20 ms instead of
/// [`WAIT_TIMEOUT_MS`], for a test that waits on a slot made late by hand. Frames the GPU does
/// finish are not waited on under it, since 20 ms is not a bound a real frame keeps.
pub(crate) fn with_short_waits<T>(f: impl FnOnce() -> T) -> T {
    SHORTENED_WAIT_MS.with(|wait| wait.set(Some(20)));
    let result = f();
    SHORTENED_WAIT_MS.with(|wait| wait.set(None));
    result
}

thread_local! {
    static TOLD_STATE: std::cell::Cell<Option<BufferState>> = const { std::cell::Cell::new(None) };
}

/// What a test under [`with_told_state`] has every command buffer's status read as.
pub(super) fn told_state() -> Option<BufferState> {
    TOLD_STATE.with(std::cell::Cell::get)
}

/// Runs `f` with the status of every command buffer read as `state` on this thread: a failure, or an
/// end that does not come, which a healthy GPU does not give. The buffers themselves run.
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

/// One frame drawn and read back.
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

/// The largest channel difference, in levels, that Metal may show against the CPU reference on
/// any pixel; any number of pixels may differ by 1 to this. The maintainer set it on 2026-12-06
/// after measuring 10,000 seeds per darkening (the amendment of the Metal slice 1 plan). It is
/// not the device bound of `identity/mod.rs` (`MAX_DEVICE_CHANNEL_DELTA` and the pixel count of
/// `meets_coordinates_bound`), which compares one GPU against itself and stays as it is. Its
/// twin is `MAX_METAL_CHANNEL_DELTA` in `framebind-gallery`'s `src/tests/scene_set/metal.rs`;
/// the two change together (rule 90).
pub(crate) const MAX_METAL_CHANNEL_DELTA: u8 = 4;

/// How many pixels of `image` differ from `reference` by more than [`MAX_METAL_CHANNEL_DELTA`]
/// in a channel, and the largest channel difference of all.
fn metal_excess(reference: &Image, image: &Image) -> (u64, u8) {
    assert_eq!(
        (reference.width, reference.height),
        (image.width, image.height),
        "the images are of different sizes"
    );
    let counts = level_counts(&reference.pixels, &image.pixels);
    (counts.above_bound, counts.largest)
}

/// Draws `scene` on a fresh renderer of `surface`, renders the reference from the same
/// `uploads`, and panics when a pixel differs by more than [`MAX_METAL_CHANNEL_DELTA`]. The
/// message holds `name` and two counts, never a pixel or a position (rule 7).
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
    // A difference of exactly the bound is within it, in any channel, on any number of pixels.
    for (x, channel) in [(0, 0), (1, 1), (2, 2), (3, 3)] {
        image.pixel_mut(x, 0)[channel] += MAX_METAL_CHANNEL_DELTA;
    }
    assert_eq!(
        metal_excess(&reference, &image),
        (0, MAX_METAL_CHANNEL_DELTA)
    );
    // One level more on two pixels, one up and one down.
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
    // The same pixel count in another shape is another image.
    let square = Image::filled(surface(4), [0; 4]);
    let wide = Image::filled(Size { w: 8, h: 2 }, [0; 4]);
    assert!(std::panic::catch_unwind(|| metal_excess(&square, &wide)).is_err());
}

// The Vulkan backend is not built for iOS, so Mac Catalyst has no value to compare with; the
// macOS build holds both and fails when they differ.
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

/// A square-cornered quad with no border.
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
    assert_eq!(wiped as u64, RING_BYTES + 4 * 16 * 16);
}

/// The cost of `scene` on a surface of `size`, with the surfaces the glass plan places priced as glass:
/// what Metal draws.
pub(super) fn cost_with_glass(scene: &Scene, size: Size) -> FrameCost {
    let facts = FrameFacts {
        surface: size,
        clear: CLEAR,
        atlas_uploaded: false,
    };
    let mut plan = GlassPlan::new();
    plan.make(scene, facts, &mut BackdropKeys::new());
    scene.cost_routed(size, ClipRouting::FragmentTest, GlassForm::Pass(&plan))
}

/// A scene with every kind the position shaders draw on a 64 by 64 surface: a quad, a shadow, a
/// line, a nearest glyph (bounds and source the same size), a scaled glyph (bounds twice the
/// source) and a colour glyph; and a glass surface, drawn as its fallback quad.
pub(super) fn every_kind_scene() -> Scene {
    let rect = |x: f32, y: f32, w: f32, h: f32| Rect { x, y, w, h };
    let source = rect(0.0, 0.0, 8.0, 8.0);
    let mut scene = Scene::default();
    scene.push_quad(Quad {
        bounds: rect(2.0, 2.0, 20.0, 20.0),
        radii: [4.0; 4],
        fill: Rgba(200, 40, 40, 255),
        border_width: 1.0,
        border: Rgba(255, 255, 255, 255),
    });
    scene.push_shadow(Shadow {
        bounds: rect(30.0, 4.0, 16.0, 16.0),
        radius: 3.0,
        blur: 4.0,
        color: Rgba(0, 0, 0, 160),
    });
    scene.push_line(Line {
        from: [4.0, 30.0],
        to: [58.0, 36.0],
        width: 3.0,
        color: Rgba(40, 200, 40, 255),
    });
    scene.push_glyph(Glyph {
        bounds: rect(4.0, 44.0, 8.0, 8.0),
        uv: source,
        color: Rgba(255, 255, 255, 255),
    });
    scene.push_glyph(Glyph {
        bounds: rect(16.0, 40.0, 16.0, 16.0),
        uv: source,
        color: Rgba(255, 255, 0, 255),
    });
    scene.push_color_glyph(ColorGlyph {
        bounds: rect(40.0, 40.0, 16.0, 16.0),
        uv: source,
        opacity: 255,
    });
    scene.push_glass(crate::test_support::glass_at(rect(44.0, 4.0, 16.0, 12.0)));
    scene
}

/// Both atlases a texture of 8 texels a side and a full region of known bytes.
pub(super) fn atlas_uploads() -> Vec<TextureUpload> {
    let grey = (0..64u8).map(|i| i * 4 + 3).collect();
    let color = (0..=255u8).map(|i| i ^ 0x5A).collect();
    vec![
        TextureUpload::Resize(8),
        TextureUpload::Region {
            x: 0,
            y: 0,
            w: 8,
            h: 8,
            data: grey,
        },
        TextureUpload::ColorResize(8),
        TextureUpload::ColorRegion {
            x: 0,
            y: 0,
            w: 8,
            h: 8,
            data: color,
        },
    ]
}

fn quad_is_non_finite(quad: &QuadInstance) -> bool {
    [quad.bounds, quad.radii, quad.fill, quad.border, quad.clip]
        .iter()
        .flatten()
        .chain([&quad.border_width])
        .any(|value| !value.is_finite())
}

/// A quad with no radius and no border.
fn plain_quad(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    }
}

/// Pixels of one scene by the size of their largest channel difference.
#[derive(Clone, Copy, Default)]
struct LevelCounts {
    at_least_1: u64,
    at_least_2: u64,
    /// Pixels with a channel difference above `MAX_METAL_CHANNEL_DELTA`.
    above_bound: u64,
    /// The largest channel difference of any pixel.
    largest: u8,
}

/// The counts of two images' pixel bytes. Both must be whole pixels of the same length: a short
/// image would be compared in part, and the rest of the other left out.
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

/// Whether an edge of the quad `[x, y, w, h]` that the rasteriser draws is near a centre line.
fn rect_has_tie([x, y, w, h]: [f32; 4]) -> bool {
    [x, x + w, y, y + h].into_iter().any(near_centre_line)
}

/// Whether a quad, shadow, glyph or colour glyph of `scene` has a drawn edge within 1/256 px of a
/// pixel-centre line, where the rasteriser's coverage steps. The drawn quad is what each vertex
/// stage emits: a quad's, a glyph's and a colour glyph's bounds as they are, a shadow's bounds
/// grown by 3 sigma on each side (`shadow_vs_main`), since the edges of a blurred shadow's own
/// rectangle are a smooth ramp with no coverage step. Lines are not tested, so the rows with
/// lines are a lower bound.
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

/// Whether an instance of any kind in `scene` holds a NaN or an infinite value.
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

/// Every opaque colour of the bias check: all 256 greys, then every channel at steps of 17.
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

/// A quad that covers no pixel: a frame with a draw and no fragment.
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

impl<O: Output> Renderer<O> {
    /// Drops the renderer as if the wait for the GPU had failed: nothing is wiped, and every
    /// buffer and texture goes to `owed.rs`. By value, so nothing uses the renderer afterwards.
    pub(crate) fn drop_after_failed_wait(mut self) {
        // SAFETY: `idle` is false, so release drops nothing, and `self` is not used afterwards.
        unsafe { self.release(false, false) };
    }

    /// Drops the renderer as if the texture clear had not run to an end while the GPU is idle:
    /// the buffers are wiped and dropped, the textures go to `owed.rs`. By value, so nothing uses the
    /// renderer afterwards.
    pub(crate) fn drop_after_failed_clear(mut self) {
        let idle = self.core.gpu_is_idle();
        // SAFETY: `idle` comes from the waits on every slot that keeps a command buffer, and
        // `self` is not used afterwards.
        unsafe { self.release(idle, false) };
    }
}

impl Renderer {
    /// The target texture, for tests that read it back.
    pub(crate) fn target_texture(&self) -> Retained<ProtocolObject<dyn MTLTexture>> {
        self.output.texture_handle()
    }

    /// The texture of `atlas`, for tests that read it back.
    pub(crate) fn atlas_texture(
        &self,
        atlas: Atlas,
    ) -> Option<Retained<ProtocolObject<dyn MTLTexture>>> {
        self.core.atlases.texture(atlas)
    }

    /// The bytes of `texture`, rows top first with no padding: a blit into a temporary shared
    /// buffer, a wait, a copy. The buffer is dropped and so wiped.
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
            // SAFETY: the source is the whole of `texture` (level 0, slice 0) and the buffer holds
            // `width * height * texel` bytes with the strides of exactly that, so no byte past the
            // buffer is written; both outlive the command buffer, which retains them.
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
            // The copy may still write the buffer: leave it alive and unwiped.
            buffer.leak();
            return Err(RenderError::Device(METAL_WAIT_TIMED_OUT));
        }
        // SAFETY: `wait_for_slot` saw the copy done, and nothing else writes this buffer.
        Ok(unsafe { buffer.bytes() }.to_vec())
    }
}
