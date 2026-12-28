//! The interface between the render thread and a renderer. It names no graphics API.

use std::fmt;
use std::sync::Arc;

use zeroize::Zeroize;

use crate::color::Rgba;
use crate::geometry::Size;
use crate::report::FrameReport;
use crate::scene::Scene;

mod deadline;

pub use deadline::BackendDeadline;

/// By this frame a backend has reported a lost GPU as [`RenderError::SurfaceLost`], counted from
/// the frame whose work the system refused. A frame's result is read only when its slot is needed
/// again.
pub const FAILED_FRAME_FOUND_BY: u32 = crate::frame::FRAMES_IN_FLIGHT + 1;

/// The two glyph atlas textures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Atlas {
    /// R8 coverage of ordinary glyphs, tinted with the text colour.
    Grey,
    /// Straight sRGB RGBA8 of colour glyphs (emoji), 4 bytes per texel. The texture is
    /// `R8G8B8A8_SRGB`, so sampling gives linear colour. The shader premultiplies it.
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

/// The number of picture slots. A [`TextureSlot`] names one of `0..MAX_PICTURE_TEXTURES`.
pub const MAX_PICTURE_TEXTURES: u32 = 128;

/// The longest side of a [`PictureUpload::Create`], in px. [`MAX_PENDING_PICTURE_BYTES`] also
/// applies, so a create of 4,096 by 4,096 is refused.
pub const MAX_PICTURE_SIDE_PX: u32 = 4096;

/// The most bytes of picture creates that wait to be drawn, counted by buffer capacity. They pile
/// up when frames are skipped or packets replaced. A create that would exceed the limit is refused:
/// its pixels are wiped and its slot is marked failed.
///
/// Packets that still sit in the render thread's inbox are not counted.
pub const MAX_PENDING_PICTURE_BYTES: usize = 32 * 1024 * 1024;

const _: () = assert!(MAX_PICTURE_TEXTURES == u128::BITS);

/// A renderer's place for one picture, filled by [`PictureUpload::Create`] and freed by
/// [`PictureUpload::Release`]. The backend chooses whether it is a texture or a region of an atlas.
///
/// An index at or past [`MAX_PICTURE_TEXTURES`] names no slot: the scene drops pictures that use
/// it, and uploads to it are refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureSlot(u32);

impl TextureSlot {
    /// The slot with this index.
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    /// The slot's index.
    pub const fn index(self) -> u32 {
        self.0
    }

    /// Whether the index is below [`MAX_PICTURE_TEXTURES`].
    pub(crate) const fn exists(self) -> bool {
        self.0 < MAX_PICTURE_TEXTURES
    }
}

/// A set of picture slots, stored as one bit per slot.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct SlotSet(u128);

impl SlotSet {
    /// An empty set.
    pub const fn new() -> Self {
        Self(0)
    }

    /// Adds `slot`. Returns false when the set already has it, or when its index is not below
    /// [`MAX_PICTURE_TEXTURES`].
    pub fn insert(&mut self, slot: TextureSlot) -> bool {
        let Some(bit) = Self::bit(slot) else {
            return false;
        };
        let added = self.0 & bit == 0;
        self.0 |= bit;
        added
    }

    /// Removes `slot`. Returns false when the set does not have it.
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

    /// Whether the set is empty.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The slots in the set, lowest index first.
    pub fn iter(self) -> impl Iterator<Item = TextureSlot> {
        (0..MAX_PICTURE_TEXTURES)
            .map(TextureSlot)
            .filter(move |&slot| self.contains(slot))
    }

    fn bit(slot: TextureSlot) -> Option<u128> {
        slot.exists().then(|| 1u128 << slot.0)
    }
}

impl fmt::Debug for SlotSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set()
            .entries(self.iter().map(TextureSlot::index))
            .finish()
    }
}

/// One step in the life of a picture slot. Not `Clone`, so pixels are never copied by accident.
#[derive(PartialEq, Eq)]
#[non_exhaustive]
pub enum PictureUpload {
    /// Puts a picture into `slot`.
    ///
    /// A create is refused when the slot already holds a picture, when a side is 0 or longer than
    /// [`MAX_PICTURE_SIDE_PX`], when `pixels` has the wrong length, or when it would exceed
    /// [`MAX_PENDING_PICTURE_BYTES`]. A refused create is wiped and its slot marked failed.
    Create {
        /// The slot to fill.
        slot: TextureSlot,
        /// Width in texels.
        width: u32,
        /// Height in texels.
        height: u32,
        /// Whether every texel has full alpha.
        opaque: bool,
        /// Premultiplied, sRGB-encoded RGBA, `width * height * 4` bytes without row padding. Wiped
        /// on drop.
        pixels: Vec<u8>,
    },
    /// Frees the picture of `slot`. Refused when the slot holds none. A release cancels a create of
    /// the same slot that is still waiting to be drawn, and the create's pixels are wiped.
    Release {
        /// The slot to free.
        slot: TextureSlot,
    },
}

/// Prints the length of the pixels, never the pixels: a picture is the user's content.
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

impl Drop for PictureUpload {
    fn drop(&mut self) {
        if let PictureUpload::Create { pixels, .. } = self {
            wipe_vec(pixels);
        }
    }
}

/// One upload step, for a glyph atlas or a picture slot. Each atlas has its own stream, which
/// begins with a resize.
///
/// **A resize makes a texture that the backend must zero itself.** Later steps send only texels
/// that are not zero, so whatever the graphics API left in the memory would show.
///
/// Regions in one frame may overlap, and the later one wins. Vulkan does not order the regions of
/// one copy command, so overlapping regions need separate commands.
#[derive(PartialEq, Eq)]
#[non_exhaustive]
pub enum TextureUpload {
    /// Creates or replaces the square grey atlas with this side in texels, every texel zero.
    Resize(u32),
    /// R8 rows for the grey atlas, `w * h` bytes without row padding. The Vulkan backend drops a
    /// region that does not fit the atlas or has the wrong length, with a warning.
    Region {
        /// Left edge in the atlas, in texels.
        x: u32,
        /// Top edge in the atlas, in texels.
        y: u32,
        /// Width in texels.
        w: u32,
        /// Height in texels.
        h: u32,
        /// The texels, row by row. Wiped on drop.
        data: Vec<u8>,
    },
    /// Creates or replaces the square colour atlas with this side in texels, every texel zero.
    ColorResize(u32),
    /// RGBA rows for the colour atlas, `w * h * 4` bytes without row padding (see
    /// [`Atlas::Color`]).
    ColorRegion {
        /// Left edge in the atlas, in texels.
        x: u32,
        /// Top edge in the atlas, in texels.
        y: u32,
        /// Width in texels.
        w: u32,
        /// Height in texels.
        h: u32,
        /// The texels, row by row. Wiped on drop.
        data: Vec<u8>,
    },
    /// Sets every texel of the grey atlas to zero.
    Clear,
    /// Sets every texel of the colour atlas to zero.
    ColorClear,
    /// A step for a picture slot.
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

/// Prints the size of a region, but neither its bytes nor its place: both can show what text was
/// drawn.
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

impl Drop for TextureUpload {
    fn drop(&mut self) {
        if let TextureUpload::Region { data, .. } | TextureUpload::ColorRegion { data, .. } = self {
            wipe_vec(data);
        }
    }
}

/// Zeroes `bytes`. Glyphs and pictures are the user's content, so no copy may stay in memory.
pub(crate) fn wipe(bytes: &mut [u8]) {
    #[cfg(test)]
    WIPED.with(|w| w.set(w.get() + bytes.len()));
    bytes.zeroize();
}

/// Zeroes the whole allocation and empties it. The spare capacity can hold pixels too, when a
/// decoder truncated the buffer.
pub(crate) fn wipe_vec(bytes: &mut Vec<u8>) {
    #[cfg(test)]
    WIPED.with(|w| w.set(w.get() + bytes.capacity()));
    bytes.zeroize();
}

#[cfg(test)]
thread_local! {
    /// Bytes zeroed by [`wipe`] and [`wipe_vec`] on this thread.
    static WIPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The number of bytes zeroed on this thread while `f` runs.
#[cfg(test)]
pub(crate) fn wiped_by(f: impl FnOnce()) -> usize {
    WIPED.with(|w| w.set(0));
    f();
    WIPED.with(std::cell::Cell::get)
}

/// The number of bytes zeroed on this thread since the running [`wiped_by`] began.
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) fn wiped_so_far() -> usize {
    WIPED.with(std::cell::Cell::get)
}

/// What a backend needs to draw one frame.
#[non_exhaustive]
pub struct FramePacket {
    /// What to draw, in physical pixels.
    pub scene: Scene,
    /// Upload steps since the last frame, in order. They apply before the scene is drawn.
    pub uploads: Vec<TextureUpload>,
    /// The background, straight sRGB.
    pub clear: Rgba,
}

impl FramePacket {
    /// A frame that applies `uploads`, then draws `scene` on `clear`.
    pub const fn new(scene: Scene, uploads: Vec<TextureUpload>, clear: Rgba) -> FramePacket {
        FramePacket {
            scene,
            uploads,
            clear,
        }
    }
}

/// Why a backend could not be made, resized or draw a frame.
#[derive(Debug)]
#[non_exhaustive]
pub enum RenderError {
    /// The device or driver lacks something the backend needs, such as Vulkan 1.1.
    Unsupported(&'static str),
    /// The window surface is gone. Drop the backend and wait for a new surface.
    SurfaceLost,
    /// The swapchain could not be recreated for the current surface.
    OutOfDate,
    /// Any other failure, with the backend's error code: a `VkResult`, an `NSError` code or one of
    /// the Metal backend's own codes.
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

/// A non-fatal condition and how often it happened since its last report. A condition that persists
/// is reported only now and then, with the count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Warning {
    /// A fixed name such as [`WARN_RING_OVERFLOW`].
    pub kind: &'static str,
    /// Occurrences since the last report, saturating.
    pub count: u32,
}

impl Warning {
    /// A warning of `kind` that happened `count` times.
    pub const fn new(kind: &'static str, count: u32) -> Warning {
        Warning { kind, count }
    }
}

/// What one frame cost, and the picture slots it could not fill.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// CPU time spent uploading, recording and submitting, in microseconds.
    pub record_and_submit_us: u32,
    /// Slots marked failed since the previous statistics: the create was refused, or a frame drew a
    /// picture whose slot has no texture. The host passes them to `App::pictures_failed`, which
    /// decodes each picture once more.
    pub failed_pictures: SlotSet,
}

/// What a [`Backend::purge`] does.
#[derive(Default)]
pub struct Purge {
    /// Uploads that have not been drawn. They go with the first frame of the purge, or with the
    /// next draw when the purge draws none.
    pub uploads: Vec<TextureUpload>,
    /// How often to present the last scene again. The Vulkan backend limits it to
    /// [`MAX_PURGE_PRESENTS`] and to one less than the number of swapchain images.
    pub presents: u32,
    /// Keep the last scene for a later redraw, such as a lock screen. Otherwise it is wiped.
    pub keep_last: bool,
    /// Present nothing, whatever the other fields say. A present to a hidden Wayland window can
    /// block forever. The Vulkan backend then runs a waiting atlas clear in its own submission. The
    /// Metal backend runs it on the CPU, as in every purge. The Direct3D backend leaves it to the
    /// next draw.
    pub off_screen: bool,
}

/// Prints the number of uploads, never their bytes.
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

/// A scene has more instances than fit a frame's part of the instance ring.
pub const WARN_RING_OVERFLOW: &str = "RingOverflow";
/// A frame was skipped because its fence did not signal in time.
pub const WARN_FENCE_TIMEOUT: &str = "FenceTimeout";
/// A frame was skipped because no swapchain image became available in time.
pub const WARN_ACQUIRE_TIMEOUT: &str = "AcquireTimeout";
/// The surface's extent differs from the size the host passed. The surface wins.
pub const WARN_EXTENT_MISMATCH: &str = "ExtentMismatch";

/// The most times a purge presents the last scene again. Swapchain images past this limit keep what
/// they last showed.
pub const MAX_PURGE_PRESENTS: u32 = 2;

/// Draws [`FramePacket`]s into a window surface. The render thread owns it.
pub trait Backend {
    /// Adapts to the surface's new size in physical pixels. A size without area draws nothing until
    /// the next resize.
    ///
    /// # Errors
    ///
    /// [`RenderError::SurfaceLost`] when the surface is gone, or another [`RenderError`] when the
    /// swapchain cannot be made.
    fn resize(&mut self, size: Size) -> Result<(), RenderError>;
    /// Applies `frame.uploads`, draws `frame.scene` over `frame.clear` and presents the result. A
    /// frame is skipped without an error when the GPU or the swapchain is late. Its uploads wait
    /// for the next frame.
    ///
    /// # Errors
    ///
    /// [`RenderError::SurfaceLost`] or [`RenderError::OutOfDate`] when the surface changed,
    /// [`RenderError::Device`] on another driver failure.
    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError>;
    /// [`Backend::draw`] with the time to show the frame, in nanoseconds on the monotonic clock
    /// (Android's `CLOCK_MONOTONIC`). The default ignores the time. The Vulkan backend uses it when
    /// [`RendererStage::PresentTiming`](crate::renderer_config::RendererStage::PresentTiming) is on
    /// and the device has `VK_GOOGLE_display_timing`.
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
    /// Wipes what earlier frames left in the backend's memory: scenes, instances and upload bytes.
    /// The host calls it when the app goes to the background or locks. [`Purge`] says what to
    /// present on the way.
    ///
    /// There is no default, so a backend cannot forget it:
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
    /// A backend that keeps nothing after a frame drops `purge`, which wipes the uploads in it:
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
    ///         drop(purge);
    ///         Ok(())
    ///     }
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// The first error of a present or of the wait for the GPU, after every wipe that was safe has
    /// run. On `SurfaceLost` and `Device` the host drops the backend, which wipes the rest. The
    /// Vulkan backend cannot wipe GPU memory when its wait for an idle device fails for another
    /// reason than a lost device. It leaks that memory.
    fn purge(&mut self, purge: Purge) -> Result<(), RenderError>;
}

/// A [`Backend`] for the render thread, with its warnings and its state.
pub trait RenderBackend: Backend + Send {
    /// The warnings that are due for a report.
    fn take_warnings(&mut self) -> Vec<Warning>;

    /// Every warning not yet reported, due or not. Called once, before the backend is dropped.
    fn flush_warnings(&mut self) -> Vec<Warning> {
        Vec::new()
    }

    /// An emptied scene the backend no longer needs, for the UI thread to reuse.
    fn take_spare_scene(&mut self) -> Option<Scene> {
        None
    }

    /// Whether the last frame may not match the surface, because it went to a swapchain of another
    /// size. Apps draw only on change, so the host has to ask for a [`redraw`](Self::redraw).
    fn stale(&self) -> bool;

    /// Draws the last frame again, into a swapchain that fits the surface.
    fn redraw(&mut self) -> Result<FrameStats, RenderError>;

    /// How many frames the backend has presented, redraws included.
    fn presented_frames(&self) -> u64;

    /// The limit the UI thread can set on this backend's waits, or `None` when it cannot cut them.
    /// Called once, before the backend moves to the render thread.
    fn deadline(&self) -> Option<Arc<BackendDeadline>> {
        None
    }

    /// The backend's part of the [`FrameReport`], or `None` when the app did not ask for one.
    /// Called after every successful draw.
    fn frame_report(&self) -> Option<FrameReport> {
        None
    }

    /// A line of the lab's replay timings to log, once. It holds fixed keys and numbers only.
    #[cfg(any(test, feature = "lab"))]
    fn take_replay_line(&mut self) -> Option<String> {
        None
    }

    /// The result of the lab's readback check to log, once: `identity stage=<name> ...`, one line
    /// per comparison, at most two. It holds fixed keys and numbers only, never a pixel, a hash or
    /// a position.
    #[cfg(any(test, feature = "lab"))]
    fn take_identity_line(&mut self) -> Option<String> {
        None
    }

    /// A line of the lab's retention check to log, once. It holds fixed keys and numbers only,
    /// never a pixel.
    #[cfg(any(test, feature = "lab"))]
    fn take_retention_line(&mut self) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests;
