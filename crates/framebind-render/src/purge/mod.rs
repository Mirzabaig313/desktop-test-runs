//! The renderer purge's decisions, with no graphics API in them: the order of the steps over
//! [`PurgeOps`], how many presents are due, and the kept scenes the purge wipes. The Vulkan
//! backend's side is in `vulkan/purge/mod.rs`.

use crate::backend::{MAX_PURGE_PRESENTS, Purge, RenderError, TextureUpload};
use crate::color::Rgba;
use crate::scene::Scene;
#[cfg(all(doc, not(target_os = "ios")))]
use crate::vulkan::VulkanBackend;

/// The scenes the backend holds on to.
#[derive(Default)]
pub(crate) struct Kept {
    /// The last scene drawn, kept so [`VulkanBackend::redraw`] can draw it again into a
    /// swapchain that matches the surface (see [`VulkanBackend::stale`]).
    pub(crate) last: Option<(Scene, Rgba)>,
    /// The scene `last` held before, emptied, until [`VulkanBackend::take_spare_scene`] hands
    /// it back to the thread that builds scenes.
    pub(crate) spare: Option<Scene>,
}

impl Kept {
    /// Keeps `scene` as the last one drawn; the one it replaces becomes the spare. A spare
    /// nobody took is wiped before it is freed.
    pub(crate) fn keep(&mut self, scene: Scene, clear: Rgba) {
        if let Some((mut old, _)) = self.last.replace((scene, clear)) {
            old.clear();
            // The render thread takes the spare after every draw, so this wipe runs only on a
            // draw whose spare was not taken, never on a steady frame.
            if let Some(mut untaken) = self.spare.replace(old) {
                untaken.wipe();
            }
        }
    }
}

/// The backend's side of a purge, called by [`run_purge`] in order.
pub(crate) trait PurgeOps {
    /// Queues `uploads` after the ones not drawn so far; whether any upload waits now.
    fn queue_uploads(&mut self, uploads: Vec<TextureUpload>) -> bool;
    /// How many images the swapchain has; 0 without a swapchain.
    fn image_count(&self) -> u32;
    /// Whether a last scene is kept to present again.
    fn has_last_scene(&self) -> bool;
    /// Draws the kept last scene as a full frame (not the stale-only redraw), applying the
    /// uploads that wait, and presents it. Whether the frame reached the presentation engine:
    /// false when it was skipped or its present found the swapchain out of date.
    fn present_last(&mut self) -> Result<bool, RenderError>;
    /// Waits until the device is idle.
    fn wait_idle(&mut self) -> Result<(), RenderError>;
    /// Clears and frees the picture textures a release gave up: those waiting for a frame's
    /// fence, and those whose release is still queued because no frame of the purge drew it,
    /// cleared in a submission of their own before any is freed. A live picture with no release
    /// queued keeps its texture. An error leaves every texture as it was, for the backend's drop
    /// to clear; the device may then not be idle. A backend that holds no picture texture does
    /// nothing.
    ///
    /// # Safety
    /// The device is idle: no submission uses a picture texture.
    unsafe fn free_released_pictures(&mut self) -> Result<(), RenderError>;
    /// Zeroes and frees the images of the glass pass, which hold what lay under each glass surface, in a
    /// submission of its own that it waits for. An error frees none: they wait for the backend's drop, or
    /// for its next clear (Metal); the device may then not be idle. A backend that holds none does nothing.
    ///
    /// # Safety
    /// The device is idle: no submission uses an image of the pass.
    unsafe fn free_glass_images(&mut self) -> Result<(), RenderError>;
    /// Wipes the whole instance ring and every staging slot's last upload
    /// (`vulkan::purge::wipe_ring_and_staging`).
    ///
    /// # Safety
    /// The device is idle: no submission reads the ring or a staging buffer.
    unsafe fn wipe_ring_and_staging(&mut self);
    /// Zeroes each glyph atlas whose clear still waits among the queued uploads, in a submission of
    /// its own that it waits for: the step of a purge that presents nothing
    /// ([`Purge::off_screen`]). The queued clear stays, with the regions after it, and the next
    /// draw runs both. An error leaves the device at work, perhaps. Only the Vulkan backend has the
    /// step; for the others the clear waits for the next draw.
    ///
    /// # Safety
    /// The device is idle: no submission uses an atlas.
    unsafe fn clear_waiting_atlases(&mut self) -> Result<(), RenderError> {
        Ok(())
    }
    /// Clears what a check of the lab keeps of the frames, in a submission of its own. Only the Vulkan
    /// backend has such a check.
    ///
    /// # Safety
    /// The device is idle: no submission is pending.
    unsafe fn clear_lab_images(&mut self) {}
    /// Wipes and drops the spare scene, and the last scene unless `keep_last`
    /// ([`Kept::wipe_scenes`]).
    fn wipe_scenes(&mut self, keep_last: bool);
    /// Forgets what partial redraw knows of the screen: the hashes and the history, so that the
    /// next frame is drawn in full (`PartialRedraw::purge`). Nothing when the path is off.
    fn forget_damage(&mut self);
}

/// Runs a purge over `ops`: forgets the damage state, queues the uploads, presents the kept
/// last scene ([`presents_due`] times; an error or a frame that does not reach the screen ends
/// the presents) and waits for the device. After a wait that succeeded it wipes the ring and staging,
/// whatever comes after; then a purge that presents nothing clears the atlases whose clear waits, and
/// every purge clears and frees the released picture textures, then the images of the
/// glass pass, and clears the lab's images, each of these only if the one before succeeded: a clear
/// that failed may leave the device at work on the command buffer the next one uses. Then it wipes the spare scene and, unless `keep_last`, the last one, and forgets the damage
/// state again. Returns the first error, of a present, of the wait, of the picture step or of the
/// glass step, after the wipes.
///
/// # Safety
/// `ops.wait_idle` returns `Ok` only once the device is idle, so that no submission reads the
/// ring or a staging buffer.
pub(crate) unsafe fn run_purge(ops: &mut impl PurgeOps, purge: Purge) -> Result<(), RenderError> {
    let Purge {
        uploads,
        presents,
        keep_last,
        off_screen,
    } = purge;
    // Before the presents, so that no present keeps pixels an image held before the purge: a
    // region would leave the pixels outside it, and those are the ones the purge exists to
    // replace.
    ops.forget_damage();
    let waiting = ops.queue_uploads(uploads);
    let due = if off_screen {
        0
    } else {
        presents_due(presents, ops.image_count(), waiting)
    };
    let presented = present_kept_frame(ops, due);
    let idle = ops.wait_idle();
    if idle.is_ok() {
        // SAFETY: `wait_idle` returned `Ok`, which happens only once the device is idle (this
        // function's contract), so no submission reads the ring or a staging buffer.
        unsafe { ops.wipe_ring_and_staging() };
    }
    let cleared = idle.and_then(|()| {
        if off_screen {
            // SAFETY: `wait_idle` returned `Ok`, which happens only once the device is idle (this
            // function's contract), so no submission uses an atlas.
            unsafe { ops.clear_waiting_atlases() }
        } else {
            Ok(())
        }
    });
    let freed = cleared
        // SAFETY: `wait_idle` returned `Ok`, which happens only once the device is idle (this
        // function's contract), and the atlases' step left it idle (its contract on `Ok`), so no
        // submission uses a picture texture.
        .and_then(|()| unsafe { ops.free_released_pictures() })
        // SAFETY: as above, and the picture step left the device idle (its own contract on `Ok`), so
        // no submission uses an image of the glass pass.
        .and_then(|()| unsafe { ops.free_glass_images() });
    if freed.is_ok() {
        // SAFETY: `wait_idle` returned `Ok`, which happens only once the device is idle (this
        // function's contract), and both steps after it left it idle (their contracts on `Ok`).
        unsafe { ops.clear_lab_images() };
    }
    // Scenes are CPU memory the GPU never reads: wiped whatever the wait returned.
    ops.wipe_scenes(keep_last);
    // The presents hashed the masked frame, whose geometry must not outlive the purge either.
    ops.forget_damage();
    presented.and(freed)
}

/// How many times to present: `asked`, capped at `images - 1` and [`MAX_PURGE_PRESENTS`];
/// once when that is 0, uploads wait and there is a swapchain, so the uploads (the atlas
/// clear) reach the GPU.
fn presents_due(asked: u32, images: u32, uploads_wait: bool) -> u32 {
    let capped = asked.min(images.saturating_sub(1)).min(MAX_PURGE_PRESENTS);
    if capped == 0 && uploads_wait && images > 0 {
        1
    } else {
        capped
    }
}

/// Presents the kept last scene up to `times` times; nothing without one. Stops at the first
/// error or the first frame that does not reach the screen: a GPU too slow for one frame
/// would hold the render thread for each further one.
fn present_kept_frame(ops: &mut impl PurgeOps, times: u32) -> Result<(), RenderError> {
    if !ops.has_last_scene() {
        return Ok(());
    }
    for _ in 0..times {
        if !ops.present_last()? {
            break;
        }
    }
    Ok(())
}

/// Wipes `scene`, if any, then drops it.
fn wipe_and_drop(scene: Option<Scene>) {
    if let Some(mut scene) = scene {
        scene.wipe();
    }
}

impl Kept {
    /// Wipes and drops the spare scene, and the last scene unless `keep_last` (a later redraw
    /// then draws nothing).
    pub(crate) fn wipe_scenes(&mut self, keep_last: bool) {
        wipe_and_drop(self.spare.take());
        if !keep_last {
            wipe_and_drop(self.last.take().map(|(scene, _)| scene));
        }
    }
}

#[cfg(test)]
mod tests;
