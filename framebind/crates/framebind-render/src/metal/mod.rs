//! The Metal backend of the renderer (Apple targets only). [`MetalBackend`] draws the scenes of
//! the position-coordinate shader set on a Metal device and presents them to a `CAMetalLayer`.
//! The shaders are the Vulkan backend's WGSL: `build.rs` translates it to MSL with naga, and the
//! library is compiled from that text when a device opens. An off-screen renderer that reads its
//! frames back serves tests and the public test handle `testing::metal`. Designs:
//! `docs/specs/2026-12-05-metal-backend-slice-1-design.md` and
//! `docs/specs/2026-12-06-metal-window-design.md`.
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
mod leak;
mod output;
mod pipelines;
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
use objc2_metal::{MTLCommandQueue, MTLPixelFormat};

use self::device::{Gpu, SharedBuffer};
use self::output::Output;
use self::pipelines::Pipelines;
#[cfg(test)]
use self::render_core::Slot;
use self::render_core::{RenderCore, wait_for_slot};
use self::target::Offscreen;
use crate::backend::{FrameStats, RenderError, TextureUpload, Warning};
use crate::color::Rgba;
use crate::cost::ClipRouting;
use crate::frame::RING_BYTES;
use crate::geometry::Size;
use crate::report::FrameReport;
use crate::scene::Scene;
use crate::testing::reference::Image;

/// The `Device` code for a buffer, texture, command buffer, encoder or function Metal did not
/// make. It lies outside every `VkResult` and every `NSError` code Metal documents.
pub(crate) const METAL_ALLOCATION_FAILED: i32 = i32::MIN;

/// The `Device` code for a wait on the last frame that ended before it finished (the readback's
/// wait). Outside every `VkResult` and `NSError` code, like [`METAL_ALLOCATION_FAILED`].
pub(crate) const METAL_WAIT_TIMED_OUT: i32 = i32::MIN + 1;

/// The `Device` code for a command buffer that ended in the error status with no `NSError`.
pub(crate) const METAL_COMMAND_FAILED: i32 = i32::MIN + 2;

/// The `Unsupported` text of a read with no unread frame: no frame was committed, or the last one
/// was read already, or a later frame was skipped.
pub(crate) const NO_UNREAD_FRAME: &str = "metal no unread frame";

/// The variable that lets device tests skip on a machine without a Metal device.
pub(crate) const SKIP_VARIABLE: &str = "FRAMEBIND_METAL_TESTS";

/// Whether `value` of [`SKIP_VARIABLE`] asks to skip: only the exact text `skip` does.
fn skips_metal(value: Option<&str>) -> bool {
    value == Some("skip")
}

/// `Some(made)` when `made` is `Ok`; `None` after one printed line when there is no Metal device
/// and `value` of [`SKIP_VARIABLE`] asks to skip; every other error as it is, so a machine
/// without a device fails a test that does not opt out.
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

/// How long a wait for a frame's event lasts, in milliseconds: the `u64` of
/// `waitUntilSignaledValue:timeoutMS:`. The twin of `vulkan::WAIT_TIMEOUT_NS`.
pub(crate) const WAIT_TIMEOUT_MS: u64 = 1_000;

/// The largest side of a 2D texture the target and the atlases may have. Every GPU family an
/// iOS 16 device has, and the Apple silicon Macs, allow 16,384. `framebind-apple` checks a
/// layer's size against the same number (`MAX_SURFACE_SIDE_PX` in `framebind-host`'s
/// `host/viewport.rs`, which `framebind-apple` re-exports).
pub(crate) const MAX_TEXTURE_SIDE_PX: u32 = 16_384;

/// The code of `error` as the `Device` code: never its text, which can quote the shader source.
fn error_code(error: &NSError) -> i32 {
    i32::try_from(error.code()).unwrap_or(i32::MAX)
}

/// The `Device` error for a failure Metal reported: its `NSError` code, never its text, which
/// can quote the shader source.
pub(crate) fn device_error(error: &NSError) -> RenderError {
    RenderError::Device(error_code(error))
}

/// The renderer: a core that draws into the texture of an [`Output`], and the drop that wipes
/// what the frames left. `Renderer` is the off-screen one, which tests and the public test
/// handle use and which reads the frame back; [`MetalBackend`] holds one over a layer.
pub(crate) struct Renderer<O: Output = Offscreen> {
    core: RenderCore,
    // The output's buffers hold drawn pixels and are wiped when dropped, which is sound only
    // once the GPU is done with them; `release(true, ..)` drops them then, and
    // `release(false, ..)` leaves them and the textures (leaked, unwiped) otherwise.
    output: ManuallyDrop<O>,
    /// Whether [`Renderer::release`] ran: it runs once.
    released: bool,
}

impl Renderer {
    /// A renderer for a surface of `surface`. A side of 0 or above [`MAX_TEXTURE_SIDE_PX`] is
    /// `Device(METAL_ALLOCATION_FAILED)`, before Metal is asked for anything.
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
        let ring = SharedBuffer::new(&gpu.device, RING_BYTES)?;
        Ok(Renderer::assemble(
            RenderCore::new(gpu, pipelines, ring),
            output,
        ))
    }

    /// The last committed frame's pixels, once its command buffer is done: waits at most
    /// [`WAIT_TIMEOUT_MS`] (`Device(METAL_WAIT_TIMED_OUT)` past it), reads the command buffer's
    /// status, copies the readback buffer into an image, then zeroes the readback buffer. A frame
    /// is read once: with no committed frame, or none since the last read (a frame that was
    /// skipped is not committed), it is `Unsupported(NO_UNREAD_FRAME)`, since the readback
    /// buffer holds zeros then.
    pub(crate) fn read_image(&mut self) -> Result<Image, RenderError> {
        let slot = match self.core.last {
            Some(slot) if self.core.flow.committed() > self.output.frames_read => slot,
            _ => return Err(RenderError::Unsupported(NO_UNREAD_FRAME)),
        };
        autoreleasepool(|_| {
            if !wait_for_slot(&self.core.gpu, &self.core.slots[slot])? {
                return Err(RenderError::Device(METAL_WAIT_TIMED_OUT));
            }
            // SAFETY: `wait_for_slot` saw the last committed frame done, and the queue runs
            // frames in order, so no later frame's copy is pending: this renderer committed none
            // after it.
            let image = unsafe { self.output.read() };
            self.output.frames_read = self.core.flow.committed();
            Ok(image)
        })
    }
}

impl<O: Output> Renderer<O> {
    /// A renderer of `core` drawing into `output`.
    fn assemble(core: RenderCore, output: O) -> Renderer<O> {
        Renderer {
            core,
            output: ManuallyDrop::new(output),
            released: false,
        }
    }

    /// Draws `scene` over `clear`. A frame whose slot is late is skipped with `FenceTimeout`
    /// and keeps its uploads for the next frame.
    pub(crate) fn draw(
        &mut self,
        scene: &Scene,
        uploads: Vec<TextureUpload>,
        clear: Rgba,
    ) -> Result<FrameStats, RenderError> {
        self.core.draw(&mut *self.output, scene, uploads, clear)
    }

    /// Turns the frame report on or off.
    pub(crate) fn set_report(&mut self, on: bool) {
        self.core.set_report(on);
    }

    /// Forgets every glass backdrop's key, so the next frame draws and blurs each again.
    pub(crate) fn forget_glass_backdrops(&mut self) {
        self.core.glass.forget_backdrops();
    }

    /// The warnings due since the last call.
    pub(crate) fn take_warnings(&mut self) -> Vec<Warning> {
        self.core.warnings.take()
    }

    /// How many frames were committed.
    pub(crate) fn committed_frames(&self) -> u64 {
        self.core.flow.committed()
    }

    /// The renderer's part of a [`FrameReport`], or `None` when the app did not ask for one:
    /// then nothing is computed. `kept` is the last scene handed over, costed on the output's
    /// size as Metal draws it (every fragment shader tests its pixel against the clip, the
    /// pricing of [`Scene::cost`]); with none the cost is empty. `render_ns` is the last
    /// committed draw's CPU time to record and commit, and `gpu_ns` the GPU time of a draw two or
    /// three before the latest (a slot's buffer is taken when the slot is used again and read
    /// once its status is `Completed`), `None` before one was read. The numbers are not all of
    /// one frame. `glass_gpu_ns` is the same for the glass pass's command buffer, of the last frame
    /// that had one and no atlas upload. A surface the last frame drew as glass is priced so. `ui_ns`
    /// is 0: the host sets it.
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

    /// Commits one command buffer that zeroes the target texture, both atlas textures and the glass
    /// pass's targets and waits for it. True at once when no frame was committed: nothing was drawn, and no atlas
    /// has a texture, since an atlas texture becomes current only with a committed frame. False
    /// when the buffer could not be made or committed, or the wait ended before the buffer did:
    /// the textures are then not known to be cleared. A buffer that ended in an error counts as
    /// ended, as for a frame: nothing more can be done for a failed device.
    fn clear_textures_and_wait(&mut self) -> bool {
        if self.core.last.is_none() {
            return true;
        }
        let Some(command_buffer) = self.core.gpu.queue.commandBuffer() else {
            return false;
        };
        if self.core.atlases.encode_release(&command_buffer).is_err()
            || self.core.glass.encode_release(&command_buffer).is_err()
            || self.output.encode_release(&command_buffer).is_err()
        {
            return false;
        }
        self.core.commit_and_wait(command_buffer)
    }

    /// Hands the target texture, the atlas textures and the glass pass's targets to a leak: they stay
    /// alive for good.
    fn leak_textures(&self) {
        self.output.leak_textures();
        self.core.atlases.leak_textures();
        self.core.glass.leak_textures();
    }

    /// The second half of the drop. With `idle` (the GPU is done with every committed frame) it
    /// drops the staging, ring and target buffers, which wipes them; with `cleared` too (the
    /// texture clear ran to an end, or no frame was committed) it releases the target, atlas and glass
    /// textures, else the textures stay alive. Without `idle`, the GPU may still read the ring
    /// and staging and write the readback buffer: every buffer and texture stays alive and
    /// unwiped, as Vulkan's drop leaks after a failed idle wait, except an output that
    /// `drops_while_busy` (the layer's), which is dropped in this case too. Runs once; the drop
    /// does nothing after it.
    ///
    /// # Safety
    /// `idle` is true only after the wait on every slot that keeps a command buffer saw the GPU
    /// done with it, and `cleared` only when the texture clear's command buffer ran to an end (or
    /// no frame was committed); and no field this drops (`staging`, `ring`, `output`, and with
    /// `cleared` `atlases` and `glass`) is used afterwards: only `Drop::drop` and a test seam that drops the
    /// renderer call it, and both use only other fields after it.
    unsafe fn release(&mut self, idle: bool, cleared: bool) {
        if std::mem::replace(&mut self.released, true) {
            return;
        }
        if !idle {
            self.leak_textures();
            if self.output.drops_while_busy() {
                // SAFETY: `released` was false, so the output was not dropped before, and it is
                // not used afterwards (this function's contract); `drops_while_busy` says the
                // running frames need nothing it owns.
                unsafe { ManuallyDrop::drop(&mut self.output) };
            }
            return;
        }
        // SAFETY: `released` was false, so no field was taken out before and none is dropped
        // twice; no field is read once it is dropped (this function's contract); `idle` says the
        // GPU is done with the buffers dropped here.
        unsafe {
            ManuallyDrop::drop(&mut self.core.staging);
            ManuallyDrop::drop(&mut self.core.ring);
            if !cleared {
                // The clear may still run: the textures outlive the target and the atlases.
                self.leak_textures();
            }
            ManuallyDrop::drop(&mut self.output);
            if cleared {
                // SAFETY: as above; `cleared` means the clear's command buffer ran to an end
                // (completed, or ended in an error, which also ends its GPU use), or no frame
                // was committed, so the GPU holds no use of the atlas textures or the glass targets.
                ManuallyDrop::drop(&mut self.core.atlases);
                ManuallyDrop::drop(&mut self.core.glass);
            }
        }
    }
}

impl<O: Output> Drop for Renderer<O> {
    fn drop(&mut self) {
        autoreleasepool(|_| {
            if !self.released {
                // The textures are zeroed after the last frame, so the zeroing queues behind it.
                let idle = self.core.gpu_is_idle();
                let cleared = idle && self.clear_textures_and_wait();
                // SAFETY: `idle` comes from the waits on every slot that keeps a command buffer,
                // `cleared` from the wait on the clear, and this is the renderer's drop: no field
                // `release` drops is used after it (the code below uses `slots`, `pipelines` and
                // `gpu`).
                unsafe { self.release(idle, cleared) };
            }
            // Metal retains what a running command buffer uses, so these go whether or not the
            // GPU is idle.
            self.core.slots = Default::default();
            // The timing may keep a command buffer too.
            self.core.timing = Default::default();
            // SAFETY: this is the renderer's drop, which runs once, and no field is used after
            // it: `gpu` and `pipelines` are dropped here and nowhere else.
            unsafe {
                ManuallyDrop::drop(&mut self.core.pipelines);
                ManuallyDrop::drop(&mut self.core.gpu);
            }
        });
    }
}
