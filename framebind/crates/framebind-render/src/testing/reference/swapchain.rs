//! A swapchain simulated on the reference: a few images drawn in rotation, each frame drawn
//! into its image the way partial redraw draws it, and checked against a full redraw.
//!
//! **What a frame does.** The damage computation ([`DamageTracker`]) hashes the scene and gives
//! the region the acquired image must redraw: the union of the damage of every frame since the
//! image was last drawn. With full damage the image is drawn as a `CLEAR` pass draws it: the
//! whole surface cleared to the frame's colour, then every instance. With a region the image
//! keeps its pixels, as a `LOAD` pass does, and inside the region's rectangles (and only there)
//! the pixels are set to the clear colour and every instance is drawn again; a write outside
//! the rectangles is dropped. The clear inside the region is part of the model: a `LOAD` keeps
//! the old frame's pixels, and nothing in a scene draws the background over them.
//!
//! **What it proves.** The image equals [`render`](super::render) of the same scene, byte for
//! byte ([`SimulatedFrame::difference`]), so the damage covered every pixel that changed, for
//! the sequences a test plays. It does not prove that a device's swapchain image keeps its
//! content between frames (the retention check on the device asks that), nor how a driver
//! draws inside a render area.
//!
//! **Rotation.** The images are acquired in a fixed order, one after another. A real
//! presentation engine may return them in another order; the damage history does not depend on
//! the order, because each image keeps the frame number it was last drawn with.
//!
//! Images begin filled with bytes no scene draws, so an image that is used before it is drawn
//! cannot pass for a cleared one.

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

/// The fewest images a simulated swapchain has.
const MIN_SIMULATED_IMAGES: usize = 2;

/// The most images a simulated swapchain has: the range of Android's swapchains.
const MAX_SIMULATED_IMAGES: usize = 5;

// The history reaches back far enough for every image count: no `DamageHistoryShort` here.
const _: () = assert!(MAX_SIMULATED_IMAGES <= MAX_DAMAGE_FRAMES);

/// The panic message of a swapchain with a number of images outside the range.
const IMAGE_COUNT_OUT_OF_RANGE: &str = "a simulated swapchain has 2 to 5 images";

/// What an image holds before its first draw and after a frame that failed part way: bytes
/// that no test scene draws.
const UNDRAWN: [u8; 4] = [0xA5; 4];

/// A swapchain of 2 to 5 images on the reference renderer. See the module doc.
pub struct SimulatedSwapchain {
    tracker: DamageTracker,
    atlases: ReferenceAtlases,
    surface: Size,
    images: Vec<Image>,
    /// For each image, the frame number the damage tracker gave the frame last drawn into it.
    last_drawn: Vec<Option<u64>>,
    /// The image the next frame acquires.
    next: usize,
    /// Which pixels a region's pass clears and draws in; tests change it.
    #[cfg(test)]
    load_areas: LoadAreas,
}

/// Which pixels a region's `LOAD` pass clears and which it draws in.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LoadAreas {
    /// The region's rectangles, cleared and drawn: the default.
    Rectangles,
    /// The region's bounding box, cleared and drawn: the pass the backend records, with the
    /// box as render area.
    Box,
    /// Cleared in the rectangles but drawn over the box: a pass that clears less than it
    /// redraws, which leaves the old frame's pixels under translucent and antialiased draws.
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

/// One frame drawn on a [`SimulatedSwapchain`]. It is read, not built: a new field may be
/// added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SimulatedFrame {
    /// The index of the image the frame was drawn into, from 0.
    pub image: usize,
    /// What the frame redrew: `None` when the whole surface was cleared and drawn, as full
    /// damage does, or the box that holds the redrawn rectangles as `[x, y, w, h]` in pixels
    /// (all zero when nothing changed).
    pub region: Option<[u32; 4]>,
    /// How the image differs from a full redraw of the same scene: no differing pixel when the
    /// damage was right. A full redraw is that redraw, so its difference is always none.
    pub difference: ImageDifference,
}

impl SimulatedSwapchain {
    /// A swapchain of `image_count` images over a surface of `surface` pixels. Its first
    /// `image_count` frames are full damage.
    ///
    /// # Panics
    ///
    /// When `image_count` is below 2 or above 5: a test asks for a count a phone does not have.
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

    /// Draws `scene` over `clear` into the next image, applying `uploads` (the frame's upload
    /// list, possibly empty) to the swapchain's atlases and picture textures first. A frame with
    /// a glyph atlas upload is full damage, as in the backend; a picture upload damages only the
    /// pictures of its slot.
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
            // A `CLEAR` pass draws the full redraw itself: nothing to compare.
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

    /// A frame that is hashed and then fails: an image is acquired and written part way, and
    /// nothing is presented (acquire out of date, a failed submit). The image keeps its frame
    /// number, so it must be redrawn in full by a later frame.
    #[cfg(test)]
    pub(crate) fn fail_frame(&mut self, scene: &Scene, clear: Rgba) {
        self.track(scene, clear, false);
        let index = self.acquire();
        self.images[index] = Image::filled(self.surface, UNDRAWN);
        self.tracker.frame_failed();
    }

    /// Changes which pixels the pass of a region frame clears and draws in.
    #[cfg(test)]
    pub(crate) fn set_load_areas(&mut self, areas: LoadAreas) {
        self.load_areas = areas;
    }

    /// The swapchain is made again over `surface`, with as many images as before: every image
    /// is new, as after a rotation or a resize.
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

    /// A `LOAD` pass over image `index`: it keeps its pixels, sets `region`'s to the clear
    /// colour and draws every instance inside `region`.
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

    /// The pixels a region's pass clears and the pixels it draws in: the region's rectangles
    /// for both.
    #[cfg(not(test))]
    fn load_areas(&self, region: &Region) -> (Vec<PixelRect>, Vec<PixelRect>) {
        let rects = region.rects().to_vec();
        (rects.clone(), rects)
    }

    /// The pixels a region's pass clears and the pixels it draws in, as [`LoadAreas`] says.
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
