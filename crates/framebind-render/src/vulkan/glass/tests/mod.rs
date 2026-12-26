//! The pass on a device, through the backend with no window (`vulkan/headless/mod.rs`), against the CPU
//! reference; and, with no device, what its passes, pipelines and device checks are made of.

#[cfg(target_os = "linux")]
mod again;
#[cfg(target_os = "linux")]
mod damage;
#[cfg(target_os = "linux")]
mod depth;
#[cfg(target_os = "linux")]
mod frames;
#[cfg(target_os = "linux")]
mod life;
#[cfg(target_os = "linux")]
mod photos;
mod plans;
#[cfg(target_os = "linux")]
mod random;

#[cfg(target_os = "linux")]
use self::device::*;

/// What the device tests share.
#[cfg(target_os = "linux")]
mod device {
    use ash::vk;

    use crate::backend::TextureUpload;
    use crate::geometry::Size;
    use crate::glass_scenes::{PAGE, SIDE};
    use crate::identity::compare_rgba;
    use crate::renderer_config::RendererConfig;
    use crate::scene::Scene;
    use crate::testing::reference::{Image, ReferenceAtlases, render_glass};
    use crate::vulkan::glass::image::GlassImage;
    use crate::vulkan::headless::Headless;

    /// The largest channel difference, in levels, a device may show against the CPU reference on any
    /// pixel: the bound Metal is held to (`MAX_METAL_CHANNEL_DELTA`).
    pub(super) const MAX_VULKAN_CHANNEL_DELTA: u8 = 4;

    pub(super) const fn square(side: u32) -> Size {
        Size { w: side, h: side }
    }

    /// The backend as an app makes it, over a surface of `side` px a side.
    pub(super) fn gpu(side: u32) -> Option<Headless> {
        Headless::new(square(side), &RendererConfig::new())
    }

    /// [`gpu`] for the scenes of [`SIDE`].
    pub(super) fn page_gpu() -> Option<Headless> {
        gpu(SIDE)
    }

    /// Draws `scene` and holds the frame to the reference's.
    pub(super) fn draw_checked(gpu: &mut Headless, what: &str, scene: Scene) -> Image {
        draw_uploading(gpu, what, scene, Vec::new(), &ReferenceAtlases::new())
    }

    /// [`draw_checked`] of a frame that carries `uploads`, after which the atlases hold `atlases`.
    pub(super) fn draw_uploading(
        gpu: &mut Headless,
        what: &str,
        scene: Scene,
        uploads: Vec<TextureUpload>,
        atlases: &ReferenceAtlases,
    ) -> Image {
        let image = gpu.draw(scene, uploads, PAGE);
        let size = Size {
            w: image.width,
            h: image.height,
        };
        assert_close(
            what,
            &render_glass(gpu.scene(), PAGE, size, atlases),
            &image,
        );
        image
    }

    pub(super) fn assert_close(what: &str, reference: &Image, image: &Image) {
        let difference = compare_rgba(&reference.pixels, &image.pixels, image.width);
        println!(
            "vulkan glass pass | {what} | differing={} largest={}",
            difference.differing_pixels, difference.max_channel_delta
        );
        assert!(
            difference.max_channel_delta <= MAX_VULKAN_CHANNEL_DELTA,
            "{what}: {difference:?}"
        );
    }

    /// Whether the last frame drew and blurred a backdrop.
    pub(super) fn blurred(gpu: &Headless) -> bool {
        gpu.backend().glass.commands(0).is_some()
    }

    /// An image of the pass, as `Headless::read` takes it.
    pub(super) type Shown = (vk::Image, Size, u32);

    fn shown(images: Vec<&GlassImage>) -> Vec<Shown> {
        let of = |image: &GlassImage| (image.handle(), image.size(), image.plan().mips);
        images.into_iter().map(of).collect()
    }

    /// The images in use: each layer's half-size one, its wide blurs and its light blur, then the page.
    pub(super) fn images(gpu: &Headless) -> Vec<Shown> {
        shown(gpu.backend().glass.kept().images())
    }

    /// The images the last frames let go, whose memory is not freed so far.
    pub(super) fn going(gpu: &Headless) -> Vec<Shown> {
        shown(gpu.backend().glass.kept().going())
    }

    pub(super) fn holds_pixels(gpu: &mut Headless, image: Shown) -> bool {
        gpu.read(image).iter().any(|byte| *byte != 0)
    }

    /// Asserts that the last frame let go of `images` and zeroed each.
    pub(super) fn assert_gone_zeroed(gpu: &mut Headless, images: &[Shown]) {
        let going = going(gpu);
        for (i, image) in images.iter().enumerate() {
            assert!(going.contains(image), "image {i} waits for its fence");
            assert!(!holds_pixels(gpu, *image), "image {i} holds pixels");
        }
    }
}
