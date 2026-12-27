//! The renderer interface the app's render thread talks to. Platform- and
//! API-neutral: the Vulkan implementation lives in `vulkan`.

use std::fmt;
use std::sync::Arc;

use zeroize::Zeroize;

use crate::color::Rgba;
use crate::geometry::Size;
use crate::report::FrameReport;
use crate::scene::Scene;

mod deadline;

pub use deadline::BackendDeadline;

/// The number of the frame, counted from a frame whose GPU work the system refuses, by whose draw a
/// backend has found that out and answers [`RenderError::SurfaceLost`]: it looks at a frame's result
/// only when it needs that frame's slot again.
pub const FAILED_FRAME_FOUND_BY: u32 = crate::frame::FRAMES_IN_FLIGHT + 1;

/// The two glyph atlas textures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Atlas {
    /// R8 coverage for ordinary glyphs, tinted with the text color.
    Grey,
    /// RGBA8 for color glyphs (emoji): straight (not premultiplied) sRGB, 4 bytes per texel
    /// in R, G, B, A order. The texture is `R8G8B8A8_SRGB`, so sampling returns linear color
    /// and the shader premultiplies it.
    Color,
}

impl Atlas {
    /// Bytes per texel in [`TextureUpload`] region data.
    pub fn bytes_per_texel(self) -> usize {
        match self {
            Atlas::Grey => 1,
            Atlas::Color => 4,
        }
    }
}

/// The most picture texture slots a renderer holds: a [`TextureSlot`] names one of
/// `0..MAX_PICTURE_TEXTURES`, and a [`SlotSet`] holds one bit for each.
pub const MAX_PICTURE_TEXTURES: u32 = 128;

/// The longest side of a picture a [`PictureUpload::Create`] may carry, in px. The picture plan
/// refuses a create with a side of 0 or past it. [`MAX_PENDING_PICTURE_BYTES`] caps one create at
/// 8,388,608 texels (32 MiB of RGBA), so a create of 4,096 by 4,096 (64 MiB) is always refused;
/// the framework's image cache keeps a decoded picture within `MAX_DECODED_IMAGE_BYTES`
/// (16 MiB).
pub const MAX_PICTURE_SIDE_PX: u32 = 4096;

/// The most bytes of picture creates a renderer keeps waiting to be drawn, each create's whole
/// buffer counted (its capacity, which a decoder's truncated buffer can hold past its length):
/// the creates of frames skipped since the last drawn one and of packets replaced before they
/// were drawn, together. The picture plan refuses a create that would take the waiting bytes
/// past it, wipes its pixels and marks its slot failed. The plan counts a replaced packet's
/// creates once the render thread takes the packet; before that, a create the host took whose
/// picture the image cache then released stays in the render thread's inbox with no byte bound.
pub const MAX_PENDING_PICTURE_BYTES: usize = 32 * 1024 * 1024;

// A `SlotSet` is one bit for each slot.
const _: () = assert!(MAX_PICTURE_TEXTURES == u128::BITS);

/// One of the renderer's picture slots: where the pixels of one picture live, as a texture of
/// its own or a region of an atlas, as the backend chooses. A slot gets its pixels through a
/// [`PictureUpload::Create`] and gives them up through a [`PictureUpload::Release`].
///
/// An index at or past [`MAX_PICTURE_TEXTURES`] names no slot: the scene drops a picture of it
/// and the picture plan refuses its upload steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureSlot(u32);

impl TextureSlot {
    /// The slot of `index`.
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    /// The slot's index.
    pub const fn index(self) -> u32 {
        self.0
    }

    /// Whether the index names a slot: it is below [`MAX_PICTURE_TEXTURES`].
    pub(crate) const fn exists(self) -> bool {
        self.0 < MAX_PICTURE_TEXTURES
    }
}

/// A set of picture slots, one bit for each of the [`MAX_PICTURE_TEXTURES`]: no heap, and
/// `Copy`.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct SlotSet(u128);

impl SlotSet {
    /// The set with no slot.
    pub const fn new() -> Self {
        Self(0)
    }

    /// Adds `slot`; false when it was in the set already or names no slot (an index at or past
    /// [`MAX_PICTURE_TEXTURES`]), which leaves the set as it was.
    pub fn insert(&mut self, slot: TextureSlot) -> bool {
        let Some(bit) = Self::bit(slot) else {
            return false;
        };
        let added = self.0 & bit == 0;
        self.0 |= bit;
        added
    }

    /// Takes `slot` out; false when it was not in the set.
    pub fn remove(&mut self, slot: TextureSlot) -> bool {
        let Some(bit) = Self::bit(slot) else {
            return false;
        };
        let held = self.0 & bit != 0;
        self.0 &= !bit;
        held
    }

    /// Whether `slot` is in the set.
    pub fn contains(self, slot: TextureSlot) -> bool {
        Self::bit(slot).is_some_and(|bit| self.0 & bit != 0)
    }

    /// Whether the set holds no slot.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The slots in the set, lowest index first.
    pub fn iter(self) -> impl Iterator<Item = TextureSlot> {
        (0..MAX_PICTURE_TEXTURES)
            .map(TextureSlot)
            .filter(move |&slot| self.contains(slot))
    }

    /// The bit of `slot`, or `None` when it names no slot.
    fn bit(slot: TextureSlot) -> Option<u128> {
        slot.exists().then(|| 1u128 << slot.0)
    }
}

/// Prints the indices of the slots in the set.
impl fmt::Debug for SlotSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set()
            .entries(self.iter().map(TextureSlot::index))
            .finish()
    }
}

/// One step of a picture slot's life, carried in [`TextureUpload::Picture`]. It is not `Clone`,
/// so no copy of the pixels is made by accident.
#[derive(PartialEq, Eq)]
#[non_exhaustive]
pub enum PictureUpload {
    /// Gives `slot`, which holds no picture, the picture `pixels`. The picture plan refuses a
    /// create into a slot that holds one, with a side of 0 or past [`MAX_PICTURE_SIDE_PX`], with
    /// pixels of another length than `width × height × 4`, or past
    /// [`MAX_PENDING_PICTURE_BYTES`]; it wipes the pixels of a refused create and marks its slot
    /// failed.
    Create {
        /// The slot that takes the picture.
        slot: TextureSlot,
        /// The width in texels.
        width: u32,
        /// The height in texels.
        height: u32,
        /// The picture has no alpha: every texel is opaque.
        opaque: bool,
        /// Tightly packed rows of premultiplied, sRGB-encoded RGBA, 4 bytes a texel in R, G, B, A
        /// order, `width × height × 4` bytes; wiped when the upload is dropped.
        pixels: Vec<u8>,
    },
    /// Frees `slot`'s picture. The picture plan refuses a release of a slot that holds none, and
    /// cancels a release that follows a create of the same slot still waiting to be drawn: both
    /// go, and the create's pixels are wiped.
    Release {
        /// The slot to free.
        slot: TextureSlot,
    },
}

/// Prints each step's slot and sizes; a create prints its byte count as `pixels_len`, never the
/// pixels: a picture is the user's content (rule 7).
impl fmt::Debug for PictureUpload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PictureUpload::Create {
                slot,
                width,
                height,
                opaque,
                pixels,
            } => f
                .debug_struct("Create")
                .field("slot", &slot.index())
                .field("width", width)
                .field("height", height)
                .field("opaque", opaque)
                .field("pixels_len", &pixels.len())
                .finish(),
            PictureUpload::Release { slot } => f
                .debug_struct("Release")
                .field("slot", &slot.index())
                .finish(),
        }
    }
}

/// A create's pixels are wiped when it goes, however it goes: recorded, refused, cancelled, or
/// dropped with the backend. The whole buffer is wiped, the spare capacity past its length too.
impl Drop for PictureUpload {
    fn drop(&mut self) {
        if let PictureUpload::Create { pixels, .. } = self {
            wipe_vec(pixels);
        }
    }
}

/// One step of an upload stream: a glyph atlas's step, each atlas with its own stream told apart
/// by [`TextureUpload::atlas`], or a picture slot's step ([`TextureUpload::Picture`]). An atlas's
/// stream starts with a resize, and a resize makes a new texture whose every texel is zero.
///
/// **A backend must zero that texture itself**, as graphics APIs hand out memory with what was in
/// it: after a resize the stream sends only the texels that are not zero. A new atlas sends its
/// glyphs, a grown one its old, smaller square. A backend that leaves the rest as it was shows old
/// memory in place of empty texels.
///
/// A region may overlap one before it in the same frame (the old square, then a glyph in its free
/// room): the later one wins. An API that leaves the order of the regions of one copy command open,
/// or does not allow them to overlap, as Vulkan, needs a command of its own for the later one.
///
/// The grey atlas keeps the variant names it had before the color atlas existed.
#[derive(PartialEq, Eq)]
#[non_exhaustive]
pub enum TextureUpload {
    /// (Re)create the square grey atlas with this side in pixels. The backend sets every texel of
    /// it to zero; no region or clear that covers it need follow.
    Resize(u32),
    /// Tightly packed R8 rows of width `w` for the grey atlas; `data.len() == w * h`. A
    /// region that does not fit the atlas, or whose data has another length, is dropped with a
    /// warning by the Vulkan backend.
    Region {
        /// Left edge in the atlas, in texels.
        x: u32,
        /// Top edge in the atlas, in texels.
        y: u32,
        /// Width in texels.
        w: u32,
        /// Height in texels.
        h: u32,
        /// The texels, row by row; wiped when the upload is dropped.
        data: Vec<u8>,
    },
    /// (Re)create the square color atlas with this side in pixels, every texel of it set to zero
    /// by the backend (see [`TextureUpload::Resize`]).
    ColorResize(u32),
    /// Tightly packed RGBA rows of width `w` for the color atlas (see [`Atlas::Color`]);
    /// `data.len() == w * h * 4`.
    ColorRegion {
        /// Left edge in the atlas, in texels.
        x: u32,
        /// Top edge in the atlas, in texels.
        y: u32,
        /// Width in texels.
        w: u32,
        /// Height in texels.
        h: u32,
        /// The texels, row by row, 4 bytes each; wiped when the upload is dropped.
        data: Vec<u8>,
    },
    /// Every texel of the grey atlas becomes zero: a blank atlas without a full region's
    /// bytes, so wiping a large atlas allocates nothing.
    Clear,
    /// Every texel of the color atlas becomes zero (see [`TextureUpload::Clear`]).
    ColorClear,
    /// A picture slot's step. The Vulkan and the Metal backend apply the steps their
    /// picture plan keeps, with a texture of its own for each slot. The CPU reference
    /// ([`ReferenceAtlases::apply`](crate::testing::reference::ReferenceAtlases::apply)) applies
    /// the steps the picture plan keeps.
    Picture(PictureUpload),
}

impl TextureUpload {
    /// A resize of `atlas`.
    pub fn resize(atlas: Atlas, side: u32) -> Self {
        match atlas {
            Atlas::Grey => TextureUpload::Resize(side),
            Atlas::Color => TextureUpload::ColorResize(side),
        }
    }

    /// A region of `atlas`.
    pub fn region(atlas: Atlas, x: u32, y: u32, w: u32, h: u32, data: Vec<u8>) -> Self {
        match atlas {
            Atlas::Grey => TextureUpload::Region { x, y, w, h, data },
            Atlas::Color => TextureUpload::ColorRegion { x, y, w, h, data },
        }
    }

    /// A clear of `atlas` to zero.
    pub fn clear(atlas: Atlas) -> Self {
        match atlas {
            Atlas::Grey => TextureUpload::Clear,
            Atlas::Color => TextureUpload::ColorClear,
        }
    }

    /// The glyph atlas this step applies to, or `None` for a picture step.
    pub fn atlas(&self) -> Option<Atlas> {
        match self {
            TextureUpload::Resize(_) | TextureUpload::Region { .. } | TextureUpload::Clear => {
                Some(Atlas::Grey)
            }
            TextureUpload::ColorResize(_)
            | TextureUpload::ColorRegion { .. }
            | TextureUpload::ColorClear => Some(Atlas::Color),
            TextureUpload::Picture(_) => None,
        }
    }
}

/// Prints each step's kind and size; a region prints its byte count as `data_len`, never the
/// bytes and never its place in the atlas: glyph pixels, and which cell of the atlas a glyph
/// took, can show what text was drawn (rule 7).
impl fmt::Debug for TextureUpload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TextureUpload::Resize(side) => f.debug_tuple("Resize").field(side).finish(),
            TextureUpload::ColorResize(side) => f.debug_tuple("ColorResize").field(side).finish(),
            TextureUpload::Region { w, h, data, .. } => {
                region_debug(f, "Region", [*w, *h], data.len())
            }
            TextureUpload::ColorRegion { w, h, data, .. } => {
                region_debug(f, "ColorRegion", [*w, *h], data.len())
            }
            TextureUpload::Clear => f.write_str("Clear"),
            TextureUpload::ColorClear => f.write_str("ColorClear"),
            TextureUpload::Picture(step) => f.debug_tuple("Picture").field(step).finish(),
        }
    }
}

/// A region as `name { w, h, data_len, .. }`.
fn region_debug(
    f: &mut fmt::Formatter<'_>,
    name: &str,
    [w, h]: [u32; 2],
    data_len: usize,
) -> fmt::Result {
    f.debug_struct(name)
        .field("w", &w)
        .field("h", &h)
        .field("data_len", &data_len)
        .finish_non_exhaustive()
}

/// A region's bytes are wiped when it goes, however it goes: recorded, superseded in the
/// queue, or dropped with the backend.
impl Drop for TextureUpload {
    fn drop(&mut self) {
        if let TextureUpload::Region { data, .. } | TextureUpload::ColorRegion { data, .. } = self {
            wipe_vec(data);
        }
    }
}

/// Zeroes `bytes` (a Vulkan or Metal buffer's mapped bytes, or the CPU reference's atlas texels)
/// before they are freed or left unused: which glyphs were drawn can tell what text was shown.
pub(crate) fn wipe(bytes: &mut [u8]) {
    #[cfg(test)]
    WIPED.with(|w| w.set(w.get() + bytes.len()));
    bytes.zeroize();
}

/// Zeroes the whole of `bytes`'s block, the spare capacity past its length too, and leaves it
/// empty: a picture's pixels may come from a buffer a decoder packed in place and truncated, and a
/// region's glyph pixels from a buffer that grew past its length, so the bytes past the length can
/// still hold the picture or the glyphs.
pub(crate) fn wipe_vec(bytes: &mut Vec<u8>) {
    #[cfg(test)]
    WIPED.with(|w| w.set(w.get() + bytes.capacity()));
    bytes.zeroize();
}

#[cfg(test)]
thread_local! {
    /// Bytes [`wipe`] and [`wipe_vec`] have zeroed on this thread (a `Vec`'s whole capacity),
    /// for tests that each copy is wiped.
    static WIPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The bytes [`wipe`] and [`wipe_vec`] zero on this thread while `f` runs.
#[cfg(test)]
pub(crate) fn wiped_by(f: impl FnOnce()) -> usize {
    WIPED.with(|w| w.set(0));
    f();
    WIPED.with(std::cell::Cell::get)
}

/// The bytes [`wipe`] and [`wipe_vec`] have zeroed on this thread since the [`wiped_by`] that is
/// running began: for a test that checks a step ran before any wipe. Only the Vulkan backend's
/// tests read it, and no iOS build has them.
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) fn wiped_so_far() -> usize {
    WIPED.with(std::cell::Cell::get)
}

/// Everything the backend needs to draw one frame.
#[non_exhaustive]
pub struct FramePacket {
    /// What to draw, in physical pixels.
    pub scene: Scene,
    /// Upload steps since the last frame, the glyph atlases' and the picture slots', in order;
    /// applied before the scene is drawn.
    pub uploads: Vec<TextureUpload>,
    /// Straight sRGB background color.
    pub clear: Rgba,
}

impl FramePacket {
    /// `scene` on `clear`, after `uploads`.
    pub const fn new(scene: Scene, uploads: Vec<TextureUpload>, clear: Rgba) -> FramePacket {
        FramePacket {
            scene,
            uploads,
            clear,
        }
    }
}

/// Why a backend could not be made, resized or draw a frame. It is non-exhaustive: a
/// `match` outside this crate needs a wildcard arm.
#[derive(Debug)]
#[non_exhaustive]
pub enum RenderError {
    /// The device or driver lacks something we need (e.g. Vulkan 1.1).
    Unsupported(&'static str),
    /// The window surface is gone; drop the backend and wait for a new one.
    SurfaceLost,
    /// The swapchain could not be recreated for the current surface.
    OutOfDate,
    /// Any other failure, as the backend's own error code: a `VkResult` value for the Vulkan
    /// backend, an `NSError` code or one of the Metal backend's fixed codes for the Metal one.
    Device(i32),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(what) => write!(f, "unsupported: {what}"),
            Self::SurfaceLost => f.write_str("surface lost"),
            Self::OutOfDate => f.write_str("swapchain out of date"),
            Self::Device(code) => write!(f, "device error {code}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// A non-fatal condition and how often it happened since it was last reported. A warning that
/// keeps happening is reported again only now and then, with the count of every occurrence
/// in between, so a renderer stuck in it neither floods the log nor goes silent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Warning {
    /// What happened: a fixed name such as [`WARN_RING_OVERFLOW`].
    pub kind: &'static str,
    /// How many times it happened since its last report (saturating at `u32::MAX`).
    pub count: u32,
}

impl Warning {
    /// `count` of `kind`.
    pub const fn new(kind: &'static str, count: u32) -> Warning {
        Warning { kind, count }
    }
}

/// What drawing one frame cost, and the picture slots it could not fill.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// CPU time spent uploading, recording and submitting the frame, in microseconds.
    pub record_and_submit_us: u32,
    /// The picture slots marked failed since the last frame's statistics: creates the picture
    /// plan refused, creates the GPU refused, and slots a frame drew a picture of with no
    /// texture. The host hands them to the app (`App::pictures_failed`), which decodes each
    /// picture once more. Empty for a backend that draws no pictures.
    pub failed_pictures: SlotSet,
}

/// What a [`Backend::purge`] does: a field bag, built with `..Default::default()`.
#[derive(Default)]
pub struct Purge {
    /// Uploads not drawn so far (the atlas clear a wipe queued, and any glyph uploads after
    /// it), applied with the purge's first frame, or with the next draw when the purge draws
    /// none.
    pub uploads: Vec<TextureUpload>,
    /// How many times to draw and present the kept last scene again. The Vulkan backend caps
    /// it at the swapchain's image count minus one and at [`MAX_PURGE_PRESENTS`].
    pub presents: u32,
    /// Keep the last scene for a later redraw (the lock screen after a lock); otherwise it is
    /// wiped too.
    pub keep_last: bool,
    /// Present nothing, whatever [`Purge::presents`] says and whatever waits: for a window
    /// nobody is shown, where a present can wait without limit (Wayland). An atlas clear among
    /// the uploads, which otherwise goes with one present, then runs on the Vulkan backend in a
    /// submission of its own; on the Metal and the Direct3D backend, whose hosts ask for no such
    /// purge, it waits for the next draw.
    pub off_screen: bool,
}

/// Prints how many uploads there are, never their bytes (glyph pixels).
impl fmt::Debug for Purge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Purge")
            .field("uploads", &self.uploads.len())
            .field("presents", &self.presents)
            .field("keep_last", &self.keep_last)
            .field("off_screen", &self.off_screen)
            .finish()
    }
}

// Warnings are reported through `take_warnings`, each kind at most once per
// `warnings::REPORT_EVERY_FRAMES` frames (600), with the number of occurrences since its last
// report.

/// Reported when a scene has more instances than a frame's ring slice.
pub const WARN_RING_OVERFLOW: &str = "RingOverflow";
/// Reported when a frame was skipped because its fence did not signal
/// within `vulkan::WAIT_TIMEOUT_NS`.
pub const WARN_FENCE_TIMEOUT: &str = "FenceTimeout";
/// Reported when a frame was skipped because no swapchain image became
/// available within `vulkan::WAIT_TIMEOUT_NS`.
pub const WARN_ACQUIRE_TIMEOUT: &str = "AcquireTimeout";
/// Reported when a swapchain was created with an extent other than the
/// size passed to `VulkanBackend::new` or `resize` (the surface's extent wins).
pub const WARN_EXTENT_MISMATCH: &str = "ExtentMismatch";

/// The most times a purge presents the kept last scene again, whatever
/// [`Purge::presents`] asks. A purge also presents at most the swapchain's image count minus
/// one times: the image on screen shows that frame already. At the bound no more presents
/// are made; the remaining swapchain images keep what they last showed.
pub const MAX_PURGE_PRESENTS: u32 = 2;

/// A renderer: draws [`FramePacket`]s into a window surface. The render thread owns it.
pub trait Backend {
    /// Tells the backend the surface's new size in physical pixels, and rebuilds what depends
    /// on it (the Vulkan swapchain). A size with no area draws nothing until the next resize.
    ///
    /// # Errors
    ///
    /// [`RenderError::SurfaceLost`] when the surface is gone, or another [`RenderError`] when
    /// the swapchain cannot be made.
    fn resize(&mut self, size: Size) -> Result<(), RenderError>;
    /// Applies `frame.uploads`, then draws `frame.scene` over `frame.clear` and presents it.
    /// A frame whose GPU work or swapchain image does not come in time is skipped, not failed
    /// (its uploads are kept for the next one).
    ///
    /// # Errors
    ///
    /// [`RenderError::SurfaceLost`] or [`RenderError::OutOfDate`] when the surface changed
    /// under it, [`RenderError::Device`] on another driver failure.
    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError>;
    /// [`Backend::draw`] with the time the frame is meant to be shown: `desired_present_ns` is
    /// in nanoseconds on the monotonic clock (Android's `CLOCK_MONOTONIC`, the clock of
    /// `Choreographer`'s frame times), or `None` for a frame with no wanted time. A backend that
    /// can give a present a wanted time does so (the Vulkan backend, with
    /// [`RendererStage::PresentTiming`](crate::renderer_config::RendererStage::PresentTiming)
    /// on and `VK_GOOGLE_display_timing` on the device); the default ignores it and calls
    /// [`Backend::draw`], which is also what a backend that has no such time does.
    ///
    /// # Errors
    ///
    /// As for [`Backend::draw`].
    fn draw_at(
        &mut self,
        frame: FramePacket,
        desired_present_ns: Option<u64>,
    ) -> Result<FrameStats, RenderError> {
        let _ = desired_present_ns;
        self.draw(frame)
    }
    /// Wipes what earlier frames left in the backend's memory: the scenes it keeps, and the
    /// instance and upload bytes it holds for the GPU (see [`Purge`]). A call of its own,
    /// never part of a frame; the host sends it when the app goes to the background or locks.
    ///
    /// Every backend implements it; there is no default, so a backend that leaves it out does
    /// not compile. The Vulkan backend forgets what partial redraw knows of the screen (so no
    /// present keeps pixels an image held before the purge), presents the kept scene again with
    /// the uploads, waits for the GPU, wipes its instance ring and staging, wipes its scenes,
    /// and forgets the damage state again. A backend that keeps nothing after a frame drops
    /// `purge` (its region bytes are wiped as they drop) and returns `Ok(())`, and says so in a
    /// comment.
    ///
    /// ```compile_fail
    /// use framebind_render::backend::{Backend, FramePacket, FrameStats, RenderError};
    /// use framebind_render::geometry::Size;
    ///
    /// struct NoPurge;
    /// impl Backend for NoPurge {
    ///     fn resize(&mut self, _: Size) -> Result<(), RenderError> {
    ///         Ok(())
    ///     }
    ///     fn draw(&mut self, _: FramePacket) -> Result<FrameStats, RenderError> {
    ///         Ok(FrameStats::default())
    ///     }
    /// }
    /// ```
    ///
    /// The same backend with the method compiles:
    ///
    /// ```
    /// use framebind_render::backend::{Backend, FramePacket, FrameStats, Purge, RenderError};
    /// use framebind_render::geometry::Size;
    ///
    /// struct KeepsNothing;
    /// impl Backend for KeepsNothing {
    ///     fn resize(&mut self, _: Size) -> Result<(), RenderError> {
    ///         Ok(())
    ///     }
    ///     fn draw(&mut self, _: FramePacket) -> Result<FrameStats, RenderError> {
    ///         Ok(FrameStats::default())
    ///     }
    ///     fn purge(&mut self, purge: Purge) -> Result<(), RenderError> {
    ///         // Keeps no scene, instance or upload after a frame: nothing to wipe.
    ///         drop(purge);
    ///         Ok(())
    ///     }
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// The first error of a present or of the wait for the GPU, returned after every wipe
    /// that was safe to run has run; as for [`Backend::draw`], `SurfaceLost` and `Device`
    /// mean the host drops the backend, whose drop wipes the rest (the Vulkan backend's drop
    /// leaves its GPU memory unwiped and leaked when its idle wait fails other than by a lost
    /// device).
    fn purge(&mut self, purge: Purge) -> Result<(), RenderError>;
}

/// A [`Backend`] the render thread can own, plus its non-fatal warnings.
pub trait RenderBackend: Backend + Send {
    /// Warnings due for a report since the last call, with how often each happened since its
    /// previous report.
    fn take_warnings(&mut self) -> Vec<Warning>;

    /// Every warning count not yet reported, due or not; called once, before the backend is
    /// dropped.
    fn flush_warnings(&mut self) -> Vec<Warning> {
        Vec::new()
    }

    /// A scene the backend no longer needs, emptied, for the UI thread (see
    /// `RenderThread::take_spare_scene`).
    fn take_spare_scene(&mut self) -> Option<Scene> {
        None
    }

    /// The last frame may not match the surface (it went to a swapchain of another size).
    /// The app draws only on change, so nothing else would replace it.
    fn stale(&self) -> bool;

    /// Draws the last frame again into a swapchain recreated for the surface.
    fn redraw(&mut self) -> Result<FrameStats, RenderError>;

    /// How many frames the backend has presented, draws and redraws alike. A skipped or failed
    /// frame does not count.
    fn presented_frames(&self) -> u64;

    /// The time this backend's waits end by, for the UI thread to set while a frame or a purge runs;
    /// `None` (the default) for a backend that does not cut its waits. Called once, before the backend
    /// moves to the render thread.
    fn deadline(&self) -> Option<Arc<BackendDeadline>> {
        None
    }

    /// The backend's part of the report (the latest numbers it has, see [`FrameReport`]), or
    /// `None` when the app did not ask for one (the default). Called after every draw that
    /// succeeded, so with no report it costs one call that returns.
    fn frame_report(&self) -> Option<FrameReport> {
        None
    }

    /// A line of the lab's replay numbers that is due, once, for the render thread to log (the
    /// default is none). The text holds fixed keys and numbers only (rule 7). Called once for
    /// each wake of the render thread, so with replay off it costs one call that returns.
    #[cfg(any(test, feature = "lab"))]
    fn take_replay_line(&mut self) -> Option<String> {
        None
    }

    /// The line of the lab's readback check that is due, once, for the render thread to log (the
    /// default is none): `identity stage=<name> ...` (`coordinates`, `self`, `clamp` or
    /// `partial`), or `identity stage=opaque order=<depth|runs> differing_pixels=<n>
    /// max_channel_delta=<d> pixels=<n> pass=<0|1>`. There is one line for each comparison, at
    /// most two, in one string separated by `\n`, which logcat prints as two lines. The text holds
    /// fixed keys and numbers only, never a pixel, a hash or a position (rule 7). Called once for
    /// each wake of the render thread, so with the check off it costs one call that returns.
    #[cfg(any(test, feature = "lab"))]
    fn take_identity_line(&mut self) -> Option<String> {
        None
    }

    /// A line of the lab's retention check that is due, once, for the render thread to log (the
    /// default is none). The text holds fixed keys and numbers only, never a pixel (rule 7).
    /// Called once for each wake of the render thread, so with the check off it costs one call
    /// that returns.
    #[cfg(any(test, feature = "lab"))]
    fn take_retention_line(&mut self) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests;
