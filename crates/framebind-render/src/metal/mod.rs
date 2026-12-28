//! The Metal backend, for Apple targets. [`MetalBackend`] draws scenes and presents them to a
//! `CAMetalLayer`. `build.rs` translates the Vulkan backend's WGSL to MSL with naga, and Metal
//! compiles that text when a device opens. An off-screen renderer that reads its frames back serves
//! the tests and `testing::metal`.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the off-screen renderer is used by tests and the public test handle only; some items serve the tests alone"
    )
)]

mod atlas;
mod backend;
mod device;
mod encode;
mod flow;
#[cfg(any(test, feature = "glass"))]
mod glass;
#[cfg(not(any(test, feature = "glass")))]
#[path = "no_glass.rs"]
mod glass;
mod layer;
mod layout;
mod output;
mod owed;
mod pictures;
mod pipelines;
mod released;
mod render_core;
mod report;
mod staging;
mod target;
#[cfg(test)]
pub(crate) mod tests;

pub use self::backend::MetalBackend;

use std::mem::ManuallyDrop;

use objc2::rc::autoreleasepool;
use objc2_foundation::NSError;
use objc2_metal::MTLPixelFormat;

use self::device::{Gpu, SharedBuffer};
use self::output::Output;
use self::owed::{Owed, Texture};
use self::pipelines::Pipelines;
#[cfg(test)]
use self::render_core::Slot;
use self::render_core::{RenderCore, Until, first_rings, wait_for_slot};
use self::target::Offscreen;
use crate::backend::{FrameStats, RenderError, SlotSet, TextureUpload, Warning};
use crate::color::Rgba;
use crate::cost::ClipRouting;
use crate::geometry::Size;
use crate::report::FrameReport;
use crate::scene::Scene;
use crate::testing::reference::Image;

/// The `Device` code for an object Metal did not make. Outside every `VkResult` and documented
/// `NSError` code, like the two below.
pub(crate) const METAL_ALLOCATION_FAILED: i32 = i32::MIN;

/// The `Device` code for a wait that timed out.
pub(crate) const METAL_WAIT_TIMED_OUT: i32 = i32::MIN + 1;

/// The `Device` code for a command buffer that failed without an `NSError`.
pub(crate) const METAL_COMMAND_FAILED: i32 = i32::MIN + 2;

/// The `Unsupported` text of a read when no frame was committed since the last read.
pub(crate) const NO_UNREAD_FRAME: &str = "metal no unread frame";

/// Set to `skip`, it lets device tests pass on a machine without a Metal device.
pub(crate) const SKIP_VARIABLE: &str = "FRAMEBIND_METAL_TESTS";

fn skips_metal(value: Option<&str>) -> bool {
    value == Some("skip")
}

/// `None` when there is no Metal device and `value` of [`SKIP_VARIABLE`] is `skip`.
pub(crate) fn skip_missing_device<T>(
    value: Option<&str>,
    made: Result<T, RenderError>,
) -> Result<Option<T>, RenderError> {
    match made {
        Ok(made) => Ok(Some(made)),
        Err(RenderError::Unsupported("metal")) if skips_metal(value) => {
            println!("no Metal device: {SKIP_VARIABLE}=skip skips this test");
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// The longest wait for a frame's event. The twin of `vulkan::WAIT_TIMEOUT_NS`.
pub(crate) const WAIT_TIMEOUT_MS: u64 = 1_000;

/// The largest side of a 2D texture on every iOS 16 device and every Apple silicon Mac. The same
/// number as `MAX_SURFACE_SIDE_PX` in `framebind-host`.
pub(crate) const MAX_TEXTURE_SIDE_PX: u32 = 16_384;

fn error_code(error: &NSError) -> i32 {
    i32::try_from(error.code()).unwrap_or(i32::MAX)
}

/// Only the code of `error`: its text can quote the shader source.
pub(crate) fn device_error(error: &NSError) -> RenderError {
    RenderError::Device(error_code(error))
}

/// Draws into the texture of an [`Output`] and wipes what the frames left when it is dropped. With
/// [`Offscreen`] it can read a frame back, and [`MetalBackend`] holds one over a layer.
pub(crate) struct Renderer<O: Output = Offscreen> {
    core: RenderCore,
    // Dropping the output wipes its buffers, so it goes only in `release`, once the GPU is done.
    output: ManuallyDrop<O>,
    released: bool,
}

impl Renderer {
    /// A side of 0 or above [`MAX_TEXTURE_SIDE_PX`] is `Device(METAL_ALLOCATION_FAILED)`.
    pub(crate) fn new(surface: Size) -> Result<Renderer, RenderError> {
        let usable = |side: u32| (1..=MAX_TEXTURE_SIDE_PX).contains(&side);
        if !usable(surface.w) || !usable(surface.h) {
            return Err(RenderError::Device(METAL_ALLOCATION_FAILED));
        }
        autoreleasepool(|_| Renderer::open(surface))
    }

    fn open(surface: Size) -> Result<Renderer, RenderError> {
        let gpu = Gpu::new()?;
        let pipelines = Pipelines::new(&gpu.device, MTLPixelFormat::RGBA8Unorm_sRGB)?;
        let output = Offscreen::new(&gpu.device, surface)?;
        let rings = first_rings(&gpu.device)?;
        Ok(Renderer::assemble(
            RenderCore::new(gpu, pipelines, rings),
            output,
        ))
    }

    /// Waits for the last committed frame, returns its pixels and zeroes the readback buffer. A
    /// frame can be read once. After that, or with no frame, it is `Unsupported(NO_UNREAD_FRAME)`.
    pub(crate) fn read_image(&mut self) -> Result<Image, RenderError> {
        let slot = match self.core.last {
            Some(slot) if self.core.flow.committed() > self.output.frames_read => slot,
            _ => return Err(RenderError::Unsupported(NO_UNREAD_FRAME)),
        };
        autoreleasepool(|_| {
            if !wait_for_slot(&self.core.gpu, &self.core.slots[slot], Until::Signalled)? {
                return Err(RenderError::Device(METAL_WAIT_TIMED_OUT));
            }
            // SAFETY: `wait_for_slot` saw the last committed frame done, and the queue runs frames
            // in order, so no copy into the buffer is pending.
            let image = unsafe { self.output.read() };
            self.output.frames_read = self.core.flow.committed();
            Ok(image)
        })
    }
}

impl<O: Output> Renderer<O> {
    fn assemble(core: RenderCore, output: O) -> Renderer<O> {
        Renderer {
            core,
            output: ManuallyDrop::new(output),
            released: false,
        }
    }

    /// A frame whose slot is late is skipped with a `FenceTimeout` warning, and its uploads wait
    /// for the next frame.
    pub(crate) fn draw(
        &mut self,
        scene: &Scene,
        uploads: Vec<TextureUpload>,
        clear: Rgba,
    ) -> Result<FrameStats, RenderError> {
        self.core.draw(&mut *self.output, scene, uploads, clear)
    }

    pub(crate) fn set_report(&mut self, on: bool) {
        self.core.set_report(on);
    }

    /// The next frame draws and blurs every backdrop again.
    pub(crate) fn forget_glass_backdrops(&mut self) {
        self.core.glass.forget_backdrops();
    }

    pub(crate) fn take_warnings(&mut self) -> Vec<Warning> {
        self.core.warnings.take()
    }

    /// The picture slots that failed since the last call. Not taken by a purge's present, so the
    /// next frame the host draws reports them.
    fn take_failed_pictures(&mut self) -> SlotSet {
        self.core.pictures.record().take_failed()
    }

    pub(crate) fn committed_frames(&self) -> u64 {
        self.core.flow.committed()
    }

    /// `None` when the app asked for no report. The numbers are not all of one frame, see
    /// [`MetalBackend`]'s `frame_report`. `kept` is the last scene handed over.
    pub(crate) fn frame_report(&self, kept: Option<&Scene>) -> Option<FrameReport> {
        let timing = &self.core.timing;
        let mut report = FrameReport::of_kept_frame(
            timing.is_on(),
            timing.render_ns(),
            timing.gpu_ns(),
            kept,
            None,
            self.output.size(),
            (ClipRouting::FragmentTest, self.core.glass.form()),
        )?;
        report.glass_gpu_ns = timing.glass_gpu_ns();
        Some(report)
    }

    fn textures(&self) -> Vec<Texture> {
        let mut textures = self.core.textures();
        self.output.add_textures(&mut textures);
        textures
    }

    /// Waits for the frames, for the drop. Returns whether the GPU is idle. The CPU has then zeroed
    /// the atlases and let them go, whatever becomes of the clear of the other textures.
    fn end_frames(&mut self) -> bool {
        let idle = self.core.gpu_is_idle();
        if idle {
            // SAFETY: every slot's frame is done, and no frame is drawn after this.
            unsafe { self.core.atlases.zero_and_free() };
        }
        idle
    }

    /// Zeroes every texture and waits. `true` only when the clear completed without an error, so
    /// that the textures may be freed.
    fn clear_textures_and_wait(&mut self) -> bool {
        let textures = self.textures();
        self.core.clear_now(&textures).is_ok()
    }

    /// Drops what the renderer owns, once. With `idle` the buffers are wiped and freed here.
    /// Without it they go to `owed.rs`, which wipes them once the frames have ended, and the output
    /// is leaked unless it `drops_while_busy`. Without `cleared` the textures go to `owed.rs` too.
    ///
    /// # Safety
    /// `idle` is true only when the GPU is done with every slot that keeps a command buffer, and
    /// `cleared` only when [`RenderCore::clear_now`] returned `Ok` for every texture. No field
    /// dropped here (`staging`, `rings`, `output`, `atlases`, `pictures`, `glass`, `released`) is
    /// used afterwards.
    unsafe fn release(&mut self, idle: bool, cleared: bool) {
        if std::mem::replace(&mut self.released, true) {
            return;
        }
        let textures = if cleared { Vec::new() } else { self.textures() };
        // SAFETY: `released` was false, so nothing here was taken or dropped before, and the caller
        // uses none of these fields afterwards. With `idle` the GPU is done with the buffers.
        // Without it `Owed` drops them once the command buffers beside them have ended. An output
        // that `drops_while_busy` owns nothing a running frame needs. `textures` keeps a reference
        // to each texture that was not cleared.
        let buffers = unsafe {
            let rings = ManuallyDrop::take(&mut self.core.rings);
            let staging = ManuallyDrop::take(&mut self.core.staging);
            let staged = staging.into_iter().filter_map(|slot| slot.buffer);
            let buffers: Vec<SharedBuffer> = staged.chain(rings).collect();
            if idle || self.output.drops_while_busy() {
                ManuallyDrop::drop(&mut self.output);
            }
            ManuallyDrop::drop(&mut self.core.atlases);
            ManuallyDrop::drop(&mut self.core.pictures);
            ManuallyDrop::drop(&mut self.core.glass);
            ManuallyDrop::drop(&mut self.core.released);
            buffers
        };
        let buffers = if idle {
            drop(buffers);
            Vec::new()
        } else {
            buffers
        };
        owed::keep(Owed {
            device: self.core.gpu.device.clone(),
            textures,
            buffers,
            running: self.core.take_running(),
        });
    }
}

impl<O: Output> Drop for Renderer<O> {
    fn drop(&mut self) {
        autoreleasepool(|_| {
            if !self.released {
                // After the last frame, so that no frame draws into a cleared texture.
                let idle = self.end_frames();
                let cleared = idle && self.clear_textures_and_wait();
                // SAFETY: `idle` comes from the waits on every slot, `cleared` from the end of the
                // clear, and the code below uses none of the fields that `release` drops.
                unsafe { self.release(idle, cleared) };
            }
            // Metal retains what a running command buffer uses, so these may go while the GPU is
            // busy.
            self.core.slots = Default::default();
            self.core.timing = Default::default();
            // SAFETY: a drop runs once, and `gpu` and `pipelines` are dropped nowhere else.
            unsafe {
                ManuallyDrop::drop(&mut self.core.pipelines);
                ManuallyDrop::drop(&mut self.core.gpu);
            }
        });
    }
}
