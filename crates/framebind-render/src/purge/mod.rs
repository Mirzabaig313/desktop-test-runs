//! The steps of a purge, for every backend: their order, how often to present, and what is kept
//! after a frame.

use crate::backend::{MAX_PURGE_PRESENTS, Purge, RenderError, TextureUpload};
use crate::color::Rgba;
use crate::scene::Scene;
#[cfg(all(doc, not(target_os = "ios")))]
use crate::vulkan::VulkanBackend;

/// The scenes a backend keeps.
#[derive(Default)]
pub(crate) struct Kept {
    /// The last scene drawn and its clear colour, for [`VulkanBackend::redraw`].
    pub(crate) last: Option<(Scene, Rgba)>,
    /// An emptied scene, for [`VulkanBackend::take_spare_scene`].
    pub(crate) spare: Option<Scene>,
}

impl Kept {
    /// Keeps `scene` and makes the one it replaces the spare.
    pub(crate) fn keep(&mut self, scene: Scene, clear: Rgba) {
        if let Some((mut old, _)) = self.last.replace((scene, clear)) {
            old.clear();
            // The spare is normally taken after every draw, so a steady frame never wipes here.
            if let Some(mut untaken) = self.spare.replace(old) {
                untaken.wipe();
            }
        }
    }
}

/// What a backend does in a purge. Called by [`run_purge`].
pub(crate) trait PurgeOps {
    /// Queues `uploads` and returns whether any upload is waiting.
    fn queue_uploads(&mut self, uploads: Vec<TextureUpload>) -> bool;
    /// The number of swapchain images, or 0 without a swapchain.
    fn image_count(&self) -> u32;
    fn has_last_scene(&self) -> bool;
    /// Draws the last scene in full, with the waiting uploads, and presents it. False when the
    /// frame did not reach the screen.
    fn present_last(&mut self) -> Result<bool, RenderError>;
    /// Waits until the device is idle.
    fn wait_idle(&mut self) -> Result<(), RenderError>;
    /// Clears and frees the textures of released pictures, including those whose release is still
    /// queued. On an error they are kept and the device may be busy.
    ///
    /// # Safety
    ///
    /// The device is idle.
    unsafe fn free_released_pictures(&mut self) -> Result<(), RenderError>;
    /// Clears and frees the images of the glass pass, which hold what lay under each surface. On an
    /// error they are kept and the device may be busy.
    ///
    /// # Safety
    ///
    /// The device is idle.
    unsafe fn free_glass_images(&mut self) -> Result<(), RenderError>;
    /// Wipes the instance ring and the staging buffers.
    ///
    /// # Safety
    ///
    /// The device is idle.
    unsafe fn wipe_ring_and_staging(&mut self);
    /// Clears each atlas whose clear is still queued. The queue stays as it is, so the next draw
    /// clears again. On an error the device may be busy.
    ///
    /// # Safety
    ///
    /// The device is idle.
    unsafe fn clear_waiting_atlases(&mut self) -> Result<(), RenderError> {
        Ok(())
    }
    /// Whether [`PurgeOps::clear_waiting_atlases`] runs in every purge, also in one that was to
    /// present: its frame may not have reached the screen. For a backend that clears without the
    /// GPU.
    fn always_clears_atlases(&self) -> bool {
        false
    }
    /// Clears the images of the lab's checks.
    ///
    /// # Safety
    ///
    /// The device is idle.
    unsafe fn clear_lab_images(&mut self) {}
    /// See [`Kept::wipe_scenes`].
    fn wipe_scenes(&mut self, keep_last: bool);
    /// Forgets the damage history, so the next frame is drawn in full.
    fn forget_damage(&mut self);
}

/// Runs a purge. Returns the first error, after every wipe that was safe has run.
///
/// Each clear on the GPU runs only when the one before succeeded, since a failed one may leave the
/// device busy.
///
/// # Safety
///
/// `ops.wait_idle` returns `Ok` only when the device is idle.
pub(crate) unsafe fn run_purge(ops: &mut impl PurgeOps, purge: Purge) -> Result<(), RenderError> {
    let Purge {
        uploads,
        presents,
        keep_last,
        off_screen,
    } = purge;
    // First of all, so that the presents redraw every pixel an image held.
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
        // SAFETY: `wait_idle` returned `Ok`, so the device is idle.
        unsafe { ops.wipe_ring_and_staging() };
    }
    let cleared = idle.and_then(|()| {
        if off_screen || ops.always_clears_atlases() {
            // SAFETY: `wait_idle` returned `Ok`, so the device is idle.
            unsafe { ops.clear_waiting_atlases() }
        } else {
            Ok(())
        }
    });
    let freed = cleared
        // SAFETY: the device is idle, and stays so when the step before returns `Ok`.
        .and_then(|()| unsafe { ops.free_released_pictures() })
        // SAFETY: as above.
        .and_then(|()| unsafe { ops.free_glass_images() });
    if freed.is_ok() {
        // SAFETY: `wait_idle` and every step after it returned `Ok`, so the device is idle.
        unsafe { ops.clear_lab_images() };
    }
    // The GPU never reads a scene, so this is safe whatever the wait returned.
    ops.wipe_scenes(keep_last);
    // The presents above hashed the frame again.
    ops.forget_damage();
    presented.and(freed)
}

/// How often to present. At least once when uploads are waiting, so that they reach the GPU, if
/// there is a swapchain.
fn presents_due(asked: u32, images: u32, uploads_wait: bool) -> u32 {
    let capped = asked.min(images.saturating_sub(1)).min(MAX_PURGE_PRESENTS);
    if capped == 0 && uploads_wait && images > 0 {
        1
    } else {
        capped
    }
}

/// Presents the last scene up to `times` times. Stops at the first frame that does not reach the
/// screen, since a slow GPU would hold up the render thread for each further one.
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

fn wipe_and_drop(scene: Option<Scene>) {
    if let Some(mut scene) = scene {
        scene.wipe();
    }
}

impl Kept {
    /// Wipes and drops the spare scene, and the last scene unless `keep_last`.
    pub(crate) fn wipe_scenes(&mut self, keep_last: bool) {
        wipe_and_drop(self.spare.take());
        if !keep_last {
            wipe_and_drop(self.last.take().map(|(scene, _)| scene));
        }
    }
}

#[cfg(test)]
mod tests;
