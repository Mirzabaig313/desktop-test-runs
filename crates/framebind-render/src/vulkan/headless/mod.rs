//! The backend with no window, for the tests that draw on a device: its frames go to the images of a
//! swapchain over `VK_EXT_headless_surface`, and each is copied out before it is presented. Mesa's software
//! device (lavapipe) has the extension, so a Linux machine with no GPU runs them; a phone's and a desktop's
//! frames take the same way through the backend but for the window.
//!
//! The device tests run on Linux. There a missing device fails them, unless `FRAMEBIND_VULKAN_TESTS` is
//! `skip`, as `FRAMEBIND_METAL_TESTS` does for Metal's.
//!
//! Mesa's headless surface lists no sRGB format, though its device draws on one and there is no display to
//! show it: the format is added to the list ([`with_srgb_format`]). The validation layer reports it as
//! `VUID-VkSwapchainCreateInfoKHR-imageFormat-01273`, which these tests alone cause.
//!
//! A test may also tell the backend that the device's memory is lazily allocated
//! ([`Headless::with_depth`]): lavapipe has no such memory, and the backend draws the opaque path with depth
//! only where it finds some, as on every phone.

use std::cell::{Cell, RefCell};
use std::ffi::CStr;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use ash::{ext, vk};

use super::device::{Gpu, HostBuffer};
use super::purge::submit_and_wait;
use super::timing::GpuTimer;
use super::{PlatformSurface, VulkanBackend};
use crate::backend::{Backend, FramePacket, FrameStats, RenderError, TextureUpload};
use crate::color::Rgba;
use crate::geometry::Size;
use crate::glass::level_size;
use crate::renderer_config::RendererConfig;
use crate::scene::Scene;
use crate::testing::reference::Image;

thread_local! {
    /// The swapchains made on this thread are ones a frame can be copied out of.
    static COPIES: Cell<bool> = const { Cell::new(false) };
    /// The device's memory types read as lazily allocated on this thread.
    static TOLD_LAZY: Cell<bool> = const { Cell::new(false) };
    /// The images of the glass pass that exist on this thread.
    static IMAGES: Cell<i64> = const { Cell::new(0) };
    /// What each release of the glass pass's images left in them, while a test watches.
    static RELEASES: RefCell<Option<Vec<(usize, usize)>>> = const { RefCell::new(None) };
    /// The passes and pipelines of the glass pass that exist on this thread, counted together.
    static PASSES: Cell<i64> = const { Cell::new(0) };
    /// The wait that ends a one-off submission fails on this thread.
    static WAITS_FAIL: Cell<bool> = const { Cell::new(false) };
    /// The device gives the glass pass no pool for its timestamps on this thread.
    static NO_TIMERS: Cell<bool> = const { Cell::new(false) };
    /// Whether the last page image of the glass pass was made with the list of its views' formats.
    static PAGE_LISTS: Cell<Option<bool>> = const { Cell::new(None) };
    /// How many one-off submissions began after one whose wait failed; `None` before one did.
    static BEGUN_AFTER_A_FAILURE: Cell<Option<u32>> = const { Cell::new(None) };
    /// How often a pass bound the pipeline that draws surfaces as glass, since the last question.
    static GLASS_BINDS: Cell<usize> = const { Cell::new(0) };
}

/// Makes the wait of every one-off submission (`purge/mod.rs`, `submit_and_wait`) fail from here on, or no
/// more: the work is submitted and may still run, as when `vkDeviceWaitIdle` finds no host memory.
pub(super) fn fail_waits(fail: bool) {
    WAITS_FAIL.set(fail);
    if fail {
        BEGUN_AFTER_A_FAILURE.set(None);
    }
}

/// Whether the wait of the one-off submission just made fails.
pub(super) fn wait_fails() -> bool {
    let fails = WAITS_FAIL.get();
    if fails && BEGUN_AFTER_A_FAILURE.get().is_none() {
        BEGUN_AFTER_A_FAILURE.set(Some(0));
    }
    fails
}

/// Notes that a one-off submission begins: it resets a command buffer.
pub(super) fn note_one_off() {
    BEGUN_AFTER_A_FAILURE.set(BEGUN_AFTER_A_FAILURE.get().map(|n| n + 1));
}

/// How many one-off submissions began after one whose wait failed, on whose buffer the device may still
/// work; `None` when none failed.
pub(super) fn begun_after_a_failure() -> Option<u32> {
    BEGUN_AFTER_A_FAILURE.get()
}

/// Makes every timer of the glass pass fail from here on, or no more.
pub(super) fn fail_timers(fail: bool) {
    NO_TIMERS.set(fail);
}

/// `timer`, just made on `d`, or `None` where a test says that it cannot be.
pub(super) fn made_timer(d: &ash::Device, timer: Option<GpuTimer>) -> Option<GpuTimer> {
    if !NO_TIMERS.get() {
        return timer;
    }
    if let Some(mut timer) = timer {
        // SAFETY: the timer was just made on `d`, and nothing was recorded with it.
        unsafe { timer.destroy(d) };
    }
    None
}

/// Notes that the glass pass's passes and pipelines were made (1) or destroyed (-1).
pub(super) fn count_passes(by: i64) {
    PASSES.set(PASSES.get() + by);
}

/// How many sets of the glass pass's passes and pipelines exist.
pub(super) fn passes() -> i64 {
    PASSES.get()
}

/// Notes that a pass, the frame's or the lab's, bound a layer's backdrop to draw its surfaces as glass.
pub(super) fn note_glass_bind() {
    GLASS_BINDS.set(GLASS_BINDS.get() + 1);
}

/// How often one did since the last call.
pub(super) fn glass_binds() -> usize {
    GLASS_BINDS.take()
}

/// What every byte of a new glass image's memory is, as if an earlier owner had left it there.
pub(super) const OLD: u8 = 0xA5;

/// Fills `memory`, of `bytes` and of type `memory_type`, with [`OLD`], where the host can write to it.
pub(super) fn fill_with_old(gpu: &Gpu, memory: vk::DeviceMemory, bytes: u64, memory_type: u32) {
    let visible = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
    let flags = gpu.memory_props.memory_types[memory_type as usize].property_flags;
    if !flags.contains(visible) {
        return;
    }
    let d = &gpu.device;
    // SAFETY: the memory was just allocated with this size from a type the host maps, and nothing uses it.
    unsafe {
        let mapped = d
            .map_memory(memory, 0, bytes, vk::MemoryMapFlags::empty())
            .expect("the memory maps");
        std::ptr::write_bytes(mapped.cast::<u8>(), OLD, bytes as usize);
        d.unmap_memory(memory);
    }
}

/// Watches the releases from here on.
pub(super) fn watch_releases() {
    RELEASES.set(Some(Vec::new()));
}

/// Each release since [`watch_releases`]: how many images it freed, and how many of them held a byte that
/// is not 0.
pub(super) fn releases() -> Vec<(usize, usize)> {
    RELEASES.take().unwrap_or_default()
}

/// Notes a release, whose images `read` gives, when a test watches.
pub(super) fn note_release(read: impl FnOnce() -> Vec<Vec<u8>>) {
    let watched = RELEASES.with_borrow(Option::is_some);
    if watched {
        let images = read();
        let dirty = images.iter().filter(|bytes| bytes.iter().any(|b| *b != 0));
        let noted = (images.len(), dirty.count());
        RELEASES.with_borrow_mut(|releases| releases.iter_mut().for_each(|r| r.push(noted)));
    }
}

/// Whether a swapchain made now has images a frame can be copied out of.
pub(super) fn copies_frames() -> bool {
    COPIES.get()
}

/// `formats`, a surface's, with the sRGB one the backend draws on: Mesa's headless surface lists none.
pub(super) fn with_srgb_format(mut formats: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    if COPIES.get() {
        let space = vk::ColorSpaceKHR::SRGB_NONLINEAR.as_raw();
        formats.push((vk::Format::R8G8B8A8_SRGB.as_raw(), space));
    }
    formats
}

/// The bits [`Gpu::memory_flags`](super::device::Gpu::memory_flags) adds to each memory type.
pub(super) fn told_lazy_bits() -> u32 {
    if TOLD_LAZY.get() {
        vk::MemoryPropertyFlags::LAZILY_ALLOCATED.as_raw()
    } else {
        0
    }
}

/// Notes that an image of the glass pass was made (1) or destroyed (-1).
pub(super) fn count_image(by: i64) {
    IMAGES.set(IMAGES.get() + by);
}

/// Notes whether a page image was made with the list of its views' formats.
pub(super) fn note_page_lists(lists: bool) {
    PAGE_LISTS.set(Some(lists));
}

/// What [`note_page_lists`] noted last; `None` when no page was made.
pub(super) fn page_lists() -> Option<bool> {
    PAGE_LISTS.get()
}

/// How many images of the glass pass exist.
pub(super) fn images() -> i64 {
    IMAGES.get()
}

/// The environment variable that lets the device tests pass on a machine with no such device.
const SKIP_VARIABLE: &str = "FRAMEBIND_VULKAN_TESTS";

/// A surface with no window.
struct NoWindow;

// SAFETY: `create` makes the surface from the instance it is given, with the one extension it lists; there
// is no window to outlive.
unsafe impl PlatformSurface for NoWindow {
    fn instance_extensions(&self) -> &'static [&'static CStr] {
        &[ext::headless_surface::NAME]
    }

    unsafe fn create(
        &self,
        entry: &ash::Entry,
        instance: &ash::Instance,
    ) -> Result<vk::SurfaceKHR, vk::Result> {
        let headless = ext::headless_surface::Instance::new(entry, instance);
        let info = vk::HeadlessSurfaceCreateInfoEXT::default();
        // SAFETY: the instance was made with the extension enabled (caller).
        unsafe { headless.create_headless_surface(&info, None) }
    }
}

/// The buffer the frame being recorded is copied into.
pub(super) struct Capture {
    buffer: HostBuffer,
    size: Size,
}

/// The most devices that exist at once. A software device has a thread for each core, and the test runner
/// runs a test on each: without a bound a machine of 48 cores would have 48 devices of 48 threads.
const MAX_DEVICES: usize = 4;

static DEVICES: Mutex<usize> = Mutex::new(0);
static DEVICE_GONE: Condvar = Condvar::new();

/// Held while a thread makes or destroys a device, or makes a swapchain. To make a swapchain, the Vulkan loader
/// before 1.4.345 walks every device of the process under one lock, while a device is made or destroyed, or a
/// driver without devices is unloaded, under another; the walk can then read freed memory (Vulkan-Loader
/// issue 1863).
static LOADER: Mutex<()> = Mutex::new(());

thread_local! {
    /// How many of this thread's calls hold [`LOADER`]: a backend that starts makes its swapchain inside.
    static HOLDS_LOADER: Cell<u32> = const { Cell::new(0) };
}

/// [`LOADER`], held until it drops. A thread that holds it already takes no second lock.
pub(super) struct LoaderHold {
    _lock: Option<MutexGuard<'static, ()>>,
}

impl LoaderHold {
    pub(super) fn take() -> LoaderHold {
        let first = HOLDS_LOADER.replace(HOLDS_LOADER.get() + 1) == 0;
        let lock = || LOADER.lock().unwrap_or_else(PoisonError::into_inner);
        LoaderHold {
            _lock: first.then(lock),
        }
    }
}

impl Drop for LoaderHold {
    fn drop(&mut self) {
        HOLDS_LOADER.set(HOLDS_LOADER.get() - 1);
    }
}

/// The right to one of [`MAX_DEVICES`]. One test holds two, and the others give theirs back meanwhile.
struct Permit;

impl Permit {
    fn wait() -> Permit {
        // A test that failed left the count right: the drop below runs all the same.
        let devices = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut devices = DEVICE_GONE
            .wait_while(devices, |devices| *devices == MAX_DEVICES)
            .unwrap_or_else(PoisonError::into_inner);
        *devices += 1;
        Permit
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        *DEVICES.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        DEVICE_GONE.notify_one();
    }
}

/// The backend over [`NoWindow`].
pub(super) struct Headless {
    /// `None` once [`Headless::end`] dropped it.
    backend: Option<VulkanBackend>,
    /// Given back after the backend is gone.
    _permit: Permit,
}

/// `made`, or `None` with no device where the environment allows that.
fn device_or_skip<T>(made: Result<T, RenderError>) -> Option<T> {
    let skips = std::env::var(SKIP_VARIABLE).is_ok_and(|value| value == "skip");
    match made {
        Ok(made) => Some(made),
        Err(RenderError::Unsupported(what)) if skips => {
            println!("no Vulkan device test: {what}");
            None
        }
        Err(e) => panic!(
            "no headless Vulkan device ({e:?}); install one (Mesa's lavapipe) or set {SKIP_VARIABLE}=skip"
        ),
    }
}

impl Headless {
    /// A backend of `config` over a surface of `size`, which draws the opaque path in runs, as every device
    /// with no lazily allocated memory does.
    pub(super) fn new(size: Size, config: &RendererConfig) -> Option<Headless> {
        let permit = Permit::wait();
        COPIES.set(true);
        let loader = LoaderHold::take();
        // SAFETY: there is no window (`NoWindow`).
        let mut backend = device_or_skip(unsafe { VulkanBackend::new(&NoWindow, size, config) })?;
        drop(loader);
        let bytes = u64::from(size.w) * u64::from(size.h) * 4;
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        let buffer = HostBuffer::new_for_readback(&backend.gpu, bytes, usage).expect("a buffer");
        backend.capture = Some(Capture { buffer, size });
        // Mesa's headless surface lists the extension that gives an acquired image back, and crashes in the
        // call: without it a frame that fails says why.
        backend.gpu.swapchain_maintenance = None;
        // A software device is over the budget, and a picture does not depend on the machine's speed.
        backend.glass.set_unlimited();
        // Nor on how long a test takes: the images grow old when a test says so (`GlassPass::age`).
        backend.glass.stop_clock();
        Some(Headless {
            backend: Some(backend),
            _permit: permit,
        })
    }

    /// [`Headless::new`] on a device that is told to have lazily allocated memory, so that the opaque path is
    /// drawn with depth.
    pub(super) fn with_depth(size: Size, config: &RendererConfig) -> Option<Headless> {
        TOLD_LAZY.set(true);
        let headless = Headless::new(size, config)?;
        assert!(headless.backend().uses_depth(), "the frames have depth");
        Some(headless)
    }

    pub(super) fn backend(&self) -> &VulkanBackend {
        self.backend.as_ref().expect("not ended")
    }

    pub(super) fn backend_mut(&mut self) -> &mut VulkanBackend {
        self.backend.as_mut().expect("not ended")
    }

    /// Draws one frame and gives its pixels, once the device is idle.
    pub(super) fn draw(&mut self, scene: Scene, uploads: Vec<TextureUpload>, clear: Rgba) -> Image {
        self.submit(scene, uploads, clear).expect("the frame draws");
        self.image()
    }

    /// Draws one frame and waits for nothing.
    pub(super) fn submit(
        &mut self,
        scene: Scene,
        uploads: Vec<TextureUpload>,
        clear: Rgba,
    ) -> Result<FrameStats, RenderError> {
        self.backend_mut().draw(FramePacket {
            scene,
            uploads,
            clear,
        })
    }

    /// The pixels of the last frame drawn, once the device is idle.
    pub(super) fn image(&mut self) -> Image {
        let backend = self.backend_mut();
        let format = backend.format.format;
        let device = &backend.gpu.device;
        let capture = backend.capture.as_ref().expect("made with one");
        // SAFETY: the wait ends every submission, among them the one that wrote the buffer, which ended with
        // a barrier to the host; the buffer is this device's.
        let bytes = unsafe {
            device.device_wait_idle().expect("the device goes idle");
            capture.buffer.invalidate(device).expect("the bytes come");
            capture.buffer.read().to_vec()
        };
        let mut image = Image::filled(capture.size, [0; 4]);
        let (pixels, texels) = (
            image.pixels.as_chunks_mut::<4>().0,
            bytes.as_chunks::<4>().0,
        );
        for (pixel, &[a, b, c, d]) in pixels.iter_mut().zip(texels) {
            *pixel = match format {
                vk::Format::B8G8R8A8_SRGB => [c, b, a, d],
                _ => [a, b, c, d],
            };
        }
        image
    }

    /// The scene of the last frame drawn.
    pub(super) fn scene(&self) -> &Scene {
        let kept = self.backend().kept.last.as_ref();
        &kept.expect("a frame was drawn").0
    }

    /// Every byte of the `mips` levels of `image`, of `size`, which lies ready to be sampled.
    pub(super) fn read(&mut self, (image, size, mips): (vk::Image, Size, u32)) -> Vec<u8> {
        let backend = self.backend_mut();
        // SAFETY: `init` made the buffer in a pool that allows its reset; the wait makes the device idle.
        unsafe {
            backend.gpu.device.device_wait_idle().expect("it goes idle");
            read_image(&backend.gpu, backend.frames[0].cmd, (image, size, mips))
        }
    }

    /// Takes the image the next frame would be drawn into, which goes to another one until
    /// [`Headless::give_back`]: with no display, every image is free again as soon as it is presented, so
    /// each frame would get the same one.
    pub(super) fn hold_image(&mut self) -> u32 {
        let backend = self.backend_mut();
        let sc = backend.swapchain.as_ref().expect("a swapchain");
        let (d, info) = (&backend.gpu.device, vk::FenceCreateInfo::default());
        let (wait, none) = (super::WAIT_TIMEOUT_NS, vk::Semaphore::null());
        // SAFETY: the fence is new, and the wait ends its use.
        unsafe {
            let fence = d.create_fence(&info, None).expect("a fence");
            let next = &backend.gpu.swapchain_fn;
            let (image, _) = next
                .acquire_next_image(sc.handle, wait, none, fence)
                .expect("an image");
            d.wait_for_fences(&[fence], true, wait).expect("it is ours");
            d.destroy_fence(fence, None);
            image
        }
    }

    /// Presents `image`, which [`Headless::hold_image`] took, with what an earlier frame drew on it.
    pub(super) fn give_back(&mut self, image: u32) {
        let backend = self.backend_mut();
        let sc = backend.swapchain.as_ref().expect("a swapchain");
        let (swapchains, images) = ([sc.handle], [image]);
        let present = vk::PresentInfoKHR::default()
            .swapchains(&swapchains)
            .image_indices(&images);
        // SAFETY: the image is acquired, and the frame that drew on it last left it ready to present.
        unsafe {
            backend
                .gpu
                .swapchain_fn
                .queue_present(backend.gpu.queue, &present)
        }
        .expect("it goes back");
    }

    /// Drops the backend, as a host does when its window goes. It panics nowhere: a failed test ends it too.
    pub(super) fn end(&mut self) {
        if let Some(mut backend) = self.backend.take() {
            if let Some(mut capture) = backend.capture.take() {
                // SAFETY: the wait ends every submission that writes the buffer, or the device is lost.
                unsafe {
                    let _ = backend.gpu.device.device_wait_idle();
                    capture.buffer.destroy(&backend.gpu.device);
                }
            }
            let _loader = LoaderHold::take();
            drop(backend);
        }
    }
}

impl Drop for Headless {
    fn drop(&mut self) {
        self.end();
        COPIES.set(false);
        TOLD_LAZY.set(false);
    }
}

/// Every byte of the `mips` levels of `image`, which is in `SHADER_READ_ONLY_OPTIMAL` before and after.
///
/// # Safety
/// The device is idle, `cmd` may be reset, and `image` has a texel of 4 bytes and `TRANSFER_SRC` usage.
pub(super) unsafe fn read_image(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    (image, size, mips): (vk::Image, Size, u32),
) -> Vec<u8> {
    let sizes: Vec<Size> = (0..mips).map(|mip| level_size(size, mip as u8)).collect();
    let bytes = |size: &Size| u64::from(size.w) * u64::from(size.h) * 4;
    let whole = sizes.iter().map(bytes).sum();
    let usage = vk::BufferUsageFlags::TRANSFER_DST;
    let mut buffer = HostBuffer::new_for_readback(gpu, whole, usage).expect("a buffer");
    let d = &gpu.device;
    let rest = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
    let copied = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
    // SAFETY: the caller's duties; the buffer holds every level, back to back.
    unsafe {
        submit_and_wait(gpu, cmd, |cmd| {
            record_layout(d, cmd, (image, mips), [rest, copied]);
            let mut offset = 0;
            for (mip, size) in (0u32..).zip(&sizes) {
                record_copy(d, cmd, (image, mip, *size), (buffer.buffer, offset));
                offset += bytes(size);
            }
            record_layout(d, cmd, (image, mips), [copied, rest]);
        })
        .expect("the copy ends");
        buffer.invalidate(d).expect("the bytes come");
        let read = buffer.read().to_vec();
        buffer.destroy(d);
        read
    }
}

/// Records the move of the `mips` levels of `image` from one layout to another, after everything before it
/// and before everything after.
///
/// # Safety
/// `cmd` records outside a render pass, and the image is in the first layout when `cmd` gets there.
unsafe fn record_layout(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    (image, mips): (vk::Image, u32),
    [from, to]: [vk::ImageLayout; 2],
) {
    let barrier = vk::ImageMemoryBarrier::default()
        .old_layout(from)
        .new_layout(to)
        .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
        .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: mips,
            base_array_layer: 0,
            layer_count: 1,
        });
    let all = vk::PipelineStageFlags::ALL_COMMANDS;
    let flags = vk::DependencyFlags::empty();
    // SAFETY: the caller's duties.
    unsafe { d.cmd_pipeline_barrier(cmd, all, all, flags, &[], &[], &[barrier]) };
}

/// Records the copy of mip level `mip` of `image`, of `size`, to `offset` of `buffer`, and makes it visible to
/// the host and to the copy of a frame after it.
///
/// # Safety
/// `cmd` records outside a render pass, the image is in `TRANSFER_SRC_OPTIMAL`, and the buffer has room.
unsafe fn record_copy(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    (image, mip, size): (vk::Image, u32, Size),
    (buffer, offset): (vk::Buffer, u64),
) {
    let region = vk::BufferImageCopy::default()
        .buffer_offset(offset)
        .image_subresource(vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: mip,
            base_array_layer: 0,
            layer_count: 1,
        })
        .image_extent(vk::Extent3D {
            width: size.w,
            height: size.h,
            depth: 1,
        });
    let written = vk::BufferMemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
        .dst_access_mask(vk::AccessFlags::HOST_READ | vk::AccessFlags::TRANSFER_WRITE)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .buffer(buffer)
        .offset(0)
        .size(vk::WHOLE_SIZE);
    let layout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
    // SAFETY: the caller's duties.
    unsafe {
        d.cmd_copy_image_to_buffer(cmd, image, layout, buffer, &[region]);
        d.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::HOST | vk::PipelineStageFlags::TRANSFER,
            vk::DependencyFlags::empty(),
            &[],
            &[written],
            &[],
        );
    }
}

impl VulkanBackend {
    /// Records the copy of the frame just drawn into swapchain image `image`, when a test asked for one.
    ///
    /// # Safety
    /// `cmd` is the frame's, recording outside a render pass right after the frame's, which left the image
    /// in `PRESENT_SRC_KHR`.
    pub(super) unsafe fn record_capture(&self, cmd: vk::CommandBuffer, image: u32) {
        let (Some(capture), Some(sc)) = (&self.capture, &self.swapchain) else {
            return;
        };
        let d = &self.gpu.device;
        let image = sc.image_handle(image).expect("the acquired image");
        let shown = vk::ImageLayout::PRESENT_SRC_KHR;
        let copied = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
        // SAFETY: the caller's duties; the swapchain's images have `TRANSFER_SRC` usage ([`copies_frames`]),
        // and the buffer holds the surface.
        unsafe {
            record_layout(d, cmd, (image, 1), [shown, copied]);
            record_copy(d, cmd, (image, 0, capture.size), (capture.buffer.buffer, 0));
            record_layout(d, cmd, (image, 1), [copied, shown]);
        }
    }
}
