//! A simulated swapchain: a few images drawn in rotation, each frame redrawing only its damage, and
//! compared with a full redraw.
//!
//! With full damage the image is cleared and drawn whole. With a region it keeps its pixels, as a
//! `LOAD` pass does. Only the region's rectangles are set to the clear colour and drawn again,
//! since nothing in a scene draws the background over the old pixels.
//!
//! An equal image shows that the damage held every pixel that changed. Whether a device's swapchain
//! image keeps its content between frames is not modelled.

use super::target::Target;
use super::{RENDER_COORDINATES, ReferenceAtlases, Routing, clear_pixel, draw_scene, render};
use crate::backend::TextureUpload;
use crate::clip::PixelRect;
use crate::color::Rgba;
use crate::damage::{Damage, DamageTracker, FrameFacts, MAX_DAMAGE_FRAMES, Region};
use crate::geometry::Size;
use crate::identity::{ImageDifference, compare_rgba};
use crate::scene::Scene;

use super::image::Image;

const MIN_SIMULATED_IMAGES: usize = 2;

/// The most that Android's swapchains have.
const MAX_SIMULATED_IMAGES: usize = 5;

// The history covers every image count.
const _: () = assert!(MAX_SIMULATED_IMAGES <= MAX_DAMAGE_FRAMES);

const IMAGE_COUNT_OUT_OF_RANGE: &str = "a simulated swapchain has 2 to 5 images";

/// An image starts with bytes that no test scene draws, so one that is used before it is drawn does
/// not look cleared.
const UNDRAWN: [u8; 4] = [0xA5; 4];

/// A swapchain of 2 to 5 images on the reference renderer, to test that a partial redraw gives the
/// image of a full one.
pub struct SimulatedSwapchain {
    tracker: DamageTracker,
    atlases: ReferenceAtlases,
    surface: Size,
    images: Vec<Image>,
    /// The frame number the damage tracker gave each image's last frame.
    last_drawn: Vec<Option<u64>>,
    /// The image the next frame acquires.
    next: usize,
    #[cfg(test)]
    load_areas: LoadAreas,
}

/// Which pixels a region's pass clears and which it draws in.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LoadAreas {
    /// The region's rectangles for both.
    Rectangles,
    /// The region's bounding box for both, as the backend's render area is.
    Box,
    /// Wrong on purpose: it draws over the old frame's pixels between the rectangles.
    ClearRectanglesDrawBox,
}

impl std::fmt::Debug for SimulatedSwapchain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimulatedSwapchain")
            .field("images", &self.images.len())
            .field("surface", &self.surface)
            .finish()
    }
}

/// One frame drawn on a [`SimulatedSwapchain`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SimulatedFrame {
    /// The index of the image the frame was drawn into.
    pub image: usize,
    /// The box around the redrawn rectangles as `[x, y, w, h]` in pixels, all zero when nothing
    /// changed. `None` when the whole surface was redrawn.
    pub region: Option<[u32; 4]>,
    /// How the image differs from a full redraw: in no pixel when the damage was right.
    pub difference: ImageDifference,
}

impl SimulatedSwapchain {
    /// A swapchain of `image_count` images over a surface of `surface` pixels. Each image's first
    /// frame is drawn whole.
    ///
    /// # Panics
    ///
    /// When `image_count` is not 2 to 5.
    pub fn new(image_count: usize, surface: Size) -> Self {
        assert!(
            (MIN_SIMULATED_IMAGES..=MAX_SIMULATED_IMAGES).contains(&image_count),
            "{IMAGE_COUNT_OUT_OF_RANGE}"
        );
        let mut swapchain = Self {
            tracker: DamageTracker::new(),
            atlases: ReferenceAtlases::new(),
            surface,
            images: Vec::new(),
            last_drawn: Vec::new(),
            next: 0,
            #[cfg(test)]
            load_areas: LoadAreas::Rectangles,
        };
        swapchain.make_images(image_count, surface);
        swapchain
    }

    /// Applies `uploads`, then draws `scene` over `clear` into the next image. A glyph atlas upload
    /// damages everything, a picture upload only the pictures of its slot.
    pub fn draw(
        &mut self,
        scene: &Scene,
        clear: Rgba,
        uploads: &[TextureUpload],
    ) -> SimulatedFrame {
        self.atlases.apply(uploads);
        self.track(scene, clear, crate::damage::atlas_uploaded(uploads));
        let index = self.acquire();
        let damage = self.tracker.region_for_image(self.last_drawn[index]);
        let full = render(scene, clear, self.surface, &self.atlases).image;
        let (region, difference) = match damage {
            // The image is the full redraw.
            Damage::Full => {
                self.images[index] = full;
                (None, ImageDifference::default())
            }
            Damage::Region(region) => {
                self.load_inside(index, scene, clear, &region);
                let bounds = region.bounds();
                let difference =
                    compare_rgba(&self.images[index].pixels, &full.pixels, self.surface.w);
                (Some([bounds.x, bounds.y, bounds.w, bounds.h]), difference)
            }
        };
        self.last_drawn[index] = self.tracker.commit();
        SimulatedFrame {
            image: index,
            region,
            difference,
        }
    }

    /// A frame that is hashed, drawn part way and not presented, as after a failed submit.
    #[cfg(test)]
    pub(crate) fn fail_frame(&mut self, scene: &Scene, clear: Rgba) {
        self.track(scene, clear, false);
        let index = self.acquire();
        self.images[index] = Image::filled(self.surface, UNDRAWN);
        self.tracker.frame_failed();
    }

    #[cfg(test)]
    pub(crate) fn set_load_areas(&mut self, areas: LoadAreas) {
        self.load_areas = areas;
    }

    /// Makes every image new, as after a rotation.
    #[cfg(test)]
    pub(crate) fn resize(&mut self, surface: Size) {
        self.make_images(self.images.len(), surface);
    }

    fn make_images(&mut self, image_count: usize, surface: Size) {
        self.surface = surface;
        self.images = (0..image_count)
            .map(|_| Image::filled(surface, UNDRAWN))
            .collect();
        self.last_drawn = vec![None; image_count];
        self.next = 0;
        let history_short = self.tracker.new_swapchain(image_count);
        debug_assert!(!history_short, "the history reaches back over every image");
    }

    fn track(&mut self, scene: &Scene, clear: Rgba, atlas_uploaded: bool) {
        let facts = FrameFacts {
            surface: self.surface,
            clear,
            atlas_uploaded,
        };
        self.tracker.track(scene, facts);
    }

    fn acquire(&mut self) -> usize {
        let index = self.next;
        self.next = (index + 1) % self.images.len();
        index
    }

    /// A `LOAD` pass over image `index`.
    fn load_inside(&mut self, index: usize, scene: &Scene, clear: Rgba, region: &Region) {
        let kept = std::mem::replace(
            &mut self.images[index],
            Image::filled(Size { w: 0, h: 0 }, UNDRAWN),
        );
        let mut target = Target::new(kept);
        let (cleared, drawn) = self.load_areas(region);
        target.load_inside(&cleared, &drawn, clear_pixel(clear));
        let routing = Routing::FragmentClip(RENDER_COORDINATES);
        draw_scene(&mut target, scene, &self.atlases, routing);
        self.images[index] = target.finish().image;
    }

    /// The pixels a region's pass clears, and those it draws in.
    #[cfg(not(test))]
    fn load_areas(&self, region: &Region) -> (Vec<PixelRect>, Vec<PixelRect>) {
        let rects = region.rects().to_vec();
        (rects.clone(), rects)
    }

    #[cfg(test)]
    fn load_areas(&self, region: &Region) -> (Vec<PixelRect>, Vec<PixelRect>) {
        let rects = region.rects().to_vec();
        let bounds = vec![region.bounds()];
        match self.load_areas {
            LoadAreas::Rectangles => (rects.clone(), rects),
            LoadAreas::Box => (bounds.clone(), bounds),
            LoadAreas::ClearRectanglesDrawBox => (rects, bounds),
        }
    }
}
