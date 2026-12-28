//! The glass pass against the CPU reference, on a device without a window
//! (`vulkan/headless/mod.rs`). `plans` needs no device.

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

    /// The largest channel difference from the CPU reference. The same bound as Metal's
    /// (`MAX_METAL_CHANNEL_DELTA`).
    pub(super) const MAX_VULKAN_CHANNEL_DELTA: u8 = 4;

    pub(super) const fn square(side: u32) -> Size {
        Size { w: side, h: side }
    }

    pub(super) fn gpu(side: u32) -> Option<Headless> {
        Headless::new(square(side), &RendererConfig::new())
    }

    pub(super) fn page_gpu() -> Option<Headless> {
        gpu(SIDE)
    }

    /// Draws `scene` and compares the frame with the reference.
    pub(super) fn draw_checked(gpu: &mut Headless, what: &str, scene: Scene) -> Image {
        draw_uploading(gpu, what, scene, Vec::new(), &ReferenceAtlases::new())
    }

    /// The atlases hold `atlases` after `uploads`.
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

    pub(super) fn blurred(gpu: &Headless) -> bool {
        gpu.backend().glass.commands(0).is_some()
    }

    /// As `Headless::read` takes it.
    pub(super) type Shown = (vk::Image, Size, u32);

    fn shown(images: Vec<&GlassImage>) -> Vec<Shown> {
        let of = |image: &GlassImage| (image.handle(), image.size(), image.plan().mips);
        images.into_iter().map(of).collect()
    }

    /// The images in use: for each layer the half-size one, the wide blurs and the light blur, then
    /// the page.
    pub(super) fn images(gpu: &Headless) -> Vec<Shown> {
        shown(gpu.backend().glass.kept().images())
    }

    /// The images that were let go but not freed yet.
    pub(super) fn going(gpu: &Headless) -> Vec<Shown> {
        shown(gpu.backend().glass.kept().going())
    }

    pub(super) fn holds_pixels(gpu: &mut Headless, image: Shown) -> bool {
        gpu.read(image).iter().any(|byte| *byte != 0)
    }

    pub(super) fn assert_gone_zeroed(gpu: &mut Headless, images: &[Shown]) {
        let going = going(gpu);
        for (i, image) in images.iter().enumerate() {
            assert!(going.contains(image), "image {i} waits for its fence");
            assert!(!holds_pixels(gpu, *image), "image {i} holds pixels");
        }
    }
}
