//! The backend without a window, for tests that draw. Its swapchain is on
//! `VK_EXT_headless_surface`, and each frame is copied out before it is presented.
//!
//! Mesa's software device (lavapipe) has the extension, so the tests need no GPU. They run on
//! Linux, where a missing device fails them unless `FRAMEBIND_VULKAN_TESTS` is `skip`.
//!
//! Two things are pretended. Mesa's headless surface lists no sRGB format, though its device draws
//! on one, so the format is added ([`with_srgb_format`]). The validation layer reports that as
//! `VUID-VkSwapchainCreateInfoKHR-imageFormat-01273`. And lavapipe has no lazily allocated memory,
//! so a test can have its memory count as such, to draw with depth ([`Headless::with_depth`]).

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
    /// Whether new swapchains have images that can be copied.
    static COPIES: Cell<bool> = const { Cell::new(false) };
    /// Whether the device's memory counts as lazily allocated.
    static TOLD_LAZY: Cell<bool> = const { Cell::new(false) };
    /// How many images the glass pass has.
    static IMAGES: Cell<i64> = const { Cell::new(0) };
    /// For each release of glass images, how many there were and how many still held something.
    static RELEASES: RefCell<Option<Vec<(usize, usize)>>> = const { RefCell::new(None) };
    /// How many sets of glass passes and pipelines exist.
    static PASSES: Cell<i64> = const { Cell::new(0) };
    /// Whether the wait of a one-off submission fails.
    static WAITS_FAIL: Cell<bool> = const { Cell::new(false) };
    /// Whether the glass pass gets no timer.
    static NO_TIMERS: Cell<bool> = const { Cell::new(false) };
    /// Whether the last page was made with the list of its views' formats.
    static PAGE_LISTS: Cell<Option<bool>> = const { Cell::new(None) };
    /// How many one-off submissions began after one whose wait failed.
    static BEGUN_AFTER_A_FAILURE: Cell<Option<u32>> = const { Cell::new(None) };
    /// How often the pipeline for glass surfaces was bound.
    static GLASS_BINDS: Cell<usize> = const { Cell::new(0) };
}

/// Makes the waits of one-off submissions fail. The work is still submitted, as when
/// `vkDeviceWaitIdle` runs out of memory.
pub(super) fn fail_waits(fail: bool) {
    WAITS_FAIL.set(fail);
    if fail {
        BEGUN_AFTER_A_FAILURE.set(None);
    }
}

pub(super) fn wait_fails() -> bool {
    let fails = WAITS_FAIL.get();
    if fails && BEGUN_AFTER_A_FAILURE.get().is_none() {
        BEGUN_AFTER_A_FAILURE.set(Some(0));
    }
    fails
}

/// A one-off submission begins, which resets a command buffer.
pub(super) fn note_one_off() {
    BEGUN_AFTER_A_FAILURE.set(BEGUN_AFTER_A_FAILURE.get().map(|n| n + 1));
}

/// `None` when no wait failed. After a failed one the device may still use the command buffer.
pub(super) fn begun_after_a_failure() -> Option<u32> {
    BEGUN_AFTER_A_FAILURE.get()
}

pub(super) fn fail_timers(fail: bool) {
    NO_TIMERS.set(fail);
}

/// Destroys the new `timer` when the test wants none.
pub(super) fn made_timer(d: &ash::Device, timer: Option<GpuTimer>) -> Option<GpuTimer> {
    if !NO_TIMERS.get() {
        return timer;
    }
    if let Some(mut timer) = timer {
        // SAFETY: nothing was recorded with the timer, which was made on `d`.
        unsafe { timer.destroy(d) };
    }
    None
}

/// `by` is 1 or -1.
pub(super) fn count_passes(by: i64) {
    PASSES.set(PASSES.get() + by);
}

pub(super) fn passes() -> i64 {
    PASSES.get()
}

/// The frame or the lab bound a layer's backdrop.
pub(super) fn note_glass_bind() {
    GLASS_BINDS.set(GLASS_BINDS.get() + 1);
}

/// Since the last call.
pub(super) fn glass_binds() -> usize {
    GLASS_BINDS.take()
}

/// Fills the memory of a new glass image, as if an earlier owner had left it.
pub(super) const OLD: u8 = 0xA5;

/// Does nothing when the host cannot write to the memory.
pub(super) fn fill_with_old(gpu: &Gpu, memory: vk::DeviceMemory, bytes: u64, memory_type: u32) {
    let visible = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
    let flags = gpu.memory_props.memory_types[memory_type as usize].property_flags;
    if !flags.contains(visible) {
        return;
    }
    let d = &gpu.device;
    // SAFETY: the memory was just allocated with this size, can be mapped, and nothing uses it.
    unsafe {
        let mapped = d
            .map_memory(memory, 0, bytes, vk::MemoryMapFlags::empty())
            .expect("the memory maps");
        std::ptr::write_bytes(mapped.cast::<u8>(), OLD, bytes as usize);
        d.unmap_memory(memory);
    }
}

pub(super) fn watch_releases() {
    RELEASES.set(Some(Vec::new()));
}

/// For each release since [`watch_releases`]: how many images it freed, and how many held a byte
/// that is not 0.
pub(super) fn releases() -> Vec<(usize, usize)> {
    RELEASES.take().unwrap_or_default()
}

/// `read` returns the bytes of each released image. It is called only when a test watches.
pub(super) fn note_release(read: impl FnOnce() -> Vec<Vec<u8>>) {
    let watched = RELEASES.with_borrow(Option::is_some);
    if watched {
        let images = read();
        let dirty = images.iter().filter(|bytes| bytes.iter().any(|b| *b != 0));
        let noted = (images.len(), dirty.count());
        RELEASES.with_borrow_mut(|releases| releases.iter_mut().for_each(|r| r.push(noted)));
    }
}

pub(super) fn copies_frames() -> bool {
    COPIES.get()
}

/// Mesa's headless surface lists no sRGB format.
pub(super) fn with_srgb_format(mut formats: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    if COPIES.get() {
        let space = vk::ColorSpaceKHR::SRGB_NONLINEAR.as_raw();
        formats.push((vk::Format::R8G8B8A8_SRGB.as_raw(), space));
    }
    formats
}

/// Added to the flags of every memory type.
pub(super) fn told_lazy_bits() -> u32 {
    if TOLD_LAZY.get() {
        vk::MemoryPropertyFlags::LAZILY_ALLOCATED.as_raw()
    } else {
        0
    }
}

/// `by` is 1 or -1.
pub(super) fn count_image(by: i64) {
    IMAGES.set(IMAGES.get() + by);
}

pub(super) fn note_page_lists(lists: bool) {
    PAGE_LISTS.set(Some(lists));
}

/// `None` when no page was made.
pub(super) fn page_lists() -> Option<bool> {
    PAGE_LISTS.get()
}

pub(super) fn images() -> i64 {
    IMAGES.get()
}

const SKIP_VARIABLE: &str = "FRAMEBIND_VULKAN_TESTS";

struct NoWindow;

// SAFETY: `create` uses the instance it is given and the one extension it lists. There is no window
// to outlive.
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
        // SAFETY: the instance has the extension enabled (caller).
        unsafe { headless.create_headless_surface(&info, None) }
    }
}

/// The buffer each frame is copied into.
pub(super) struct Capture {
    buffer: HostBuffer,
    size: Size,
}

/// A software device starts a thread for each core, and the test runner runs a test on each core.
const MAX_DEVICES: usize = 4;

static DEVICES: Mutex<usize> = Mutex::new(0);
static DEVICE_GONE: Condvar = Condvar::new();

/// Held while a device is made or destroyed, and while a swapchain is made. Before version 1.4.345
/// the Vulkan loader can read freed memory when both happen at once (Vulkan-Loader issue 1863).
static LOADER: Mutex<()> = Mutex::new(());

thread_local! {
    /// A backend that starts makes its swapchain while it holds the lock.
    static HOLDS_LOADER: Cell<u32> = const { Cell::new(0) };
}

/// Can be taken again by the thread that holds it.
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

/// One of [`MAX_DEVICES`].
struct Permit;

impl Permit {
    fn wait() -> Permit {
        // A test that failed still gave its permit back.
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

/// The backend without a window.
pub(super) struct Headless {
    /// `None` after [`Headless::end`].
    backend: Option<VulkanBackend>,
    /// Dropped after the backend.
    _permit: Permit,
}

/// `None` when there is no device and the environment allows that.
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
    /// Draws the opaque path in runs.
    pub(super) fn new(size: Size, config: &RendererConfig) -> Option<Headless> {
        let permit = Permit::wait();
        COPIES.set(true);
        let loader = LoaderHold::take();
        // SAFETY: there is no window.
        let mut backend = device_or_skip(unsafe { VulkanBackend::new(&NoWindow, size, config) })?;
        drop(loader);
        let bytes = u64::from(size.w) * u64::from(size.h) * 4;
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        let buffer = HostBuffer::new_for_readback(&backend.gpu, bytes, usage).expect("a buffer");
        backend.capture = Some(Capture { buffer, size });
        // Mesa's headless surface lists the extension that releases an image, but crashes in the
        // call.
        backend.gpu.swapchain_maintenance = None;
        // A software device is always over the budget.
        backend.glass.set_unlimited();
        // Images grow old only with `GlassPass::age`.
        backend.glass.stop_clock();
        Some(Headless {
            backend: Some(backend),
            _permit: permit,
        })
    }

    /// Draws the opaque path with depth.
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

    /// Draws a frame and returns its pixels.
    pub(super) fn draw(&mut self, scene: Scene, uploads: Vec<TextureUpload>, clear: Rgba) -> Image {
        self.submit(scene, uploads, clear).expect("the frame draws");
        self.image()
    }

    /// Draws a frame without waiting for it.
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

    /// The pixels of the last frame.
    pub(super) fn image(&mut self) -> Image {
        let backend = self.backend_mut();
        let format = backend.format.format;
        let device = &backend.gpu.device;
        let capture = backend.capture.as_ref().expect("made with one");
        // SAFETY: after the wait no submission writes the buffer. The last one ended with a barrier
        // to the host.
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

    /// The scene of the last frame.
    pub(super) fn scene(&self) -> &Scene {
        let kept = self.backend().kept.last.as_ref();
        &kept.expect("a frame was drawn").0
    }

    /// The bytes of every mip level of `image`, which is ready to be sampled.
    pub(super) fn read(&mut self, (image, size, mips): (vk::Image, Size, u32)) -> Vec<u8> {
        let backend = self.backend_mut();
        // SAFETY: the wait makes the device idle, and `init` made the buffer in a pool that allows
        // its reset.
        unsafe {
            backend.gpu.device.device_wait_idle().expect("it goes idle");
            read_image(&backend.gpu, backend.frames[0].cmd, (image, size, mips))
        }
    }

    /// Acquires the next image until [`Headless::give_back`], so that frames go to another one.
    /// Without a display each image is free again at once, and every frame would get the same.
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

    /// Presents an image from [`Headless::hold_image`] with its old content.
    pub(super) fn give_back(&mut self, image: u32) {
        let backend = self.backend_mut();
        let sc = backend.swapchain.as_ref().expect("a swapchain");
        let (swapchains, images) = ([sc.handle], [image]);
        let present = vk::PresentInfoKHR::default()
            .swapchains(&swapchains)
            .image_indices(&images);
        // SAFETY: the image is acquired, and its last frame left it ready to present.
        unsafe {
            backend
                .gpu
                .swapchain_fn
                .queue_present(backend.gpu.queue, &present)
        }
        .expect("it goes back");
    }

    /// Drops the backend. Does not panic, since it also runs after a failed test.
    pub(super) fn end(&mut self) {
        if let Some(mut backend) = self.backend.take() {
            if let Some(mut capture) = backend.capture.take() {
                // SAFETY: after the wait no submission writes the buffer, or the device is lost.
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

/// The bytes of every mip level of `image`, which is in `SHADER_READ_ONLY_OPTIMAL` before and
/// after.
///
/// # Safety
/// The device is idle, `cmd` may be reset, and `image` has 4 bytes per texel and `TRANSFER_SRC`
/// usage.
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
    // SAFETY: this function's contract. The buffer holds every level.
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

/// Moves the image between layouts, after everything before and before everything after.
///
/// # Safety
/// `cmd` is recording outside a render pass, and the image is in the first layout when `cmd` gets
/// here.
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
    // SAFETY: this function's contract.
    unsafe { d.cmd_pipeline_barrier(cmd, all, all, flags, &[], &[], &[barrier]) };
}

/// Copies one mip level to `offset` of `buffer`, visible to the host and to later copies.
///
/// # Safety
/// `cmd` is recording outside a render pass, the image is in `TRANSFER_SRC_OPTIMAL`, and the buffer
/// has room.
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
    // SAFETY: this function's contract.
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
    /// Copies the frame out of its swapchain image.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass, after the frame's pass, which left the image in
    /// `PRESENT_SRC_KHR`.
    pub(super) unsafe fn record_capture(&self, cmd: vk::CommandBuffer, image: u32) {
        let (Some(capture), Some(sc)) = (&self.capture, &self.swapchain) else {
            return;
        };
        let d = &self.gpu.device;
        let image = sc.image_handle(image).expect("the acquired image");
        let shown = vk::ImageLayout::PRESENT_SRC_KHR;
        let copied = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
        // SAFETY: this function's contract. The images have `TRANSFER_SRC` usage
        // ([`copies_frames`]), and the buffer has the size of the surface.
        unsafe {
            record_layout(d, cmd, (image, 1), [shown, copied]);
            record_copy(d, cmd, (image, 0, capture.size), (capture.buffer.buffer, 0));
            record_layout(d, cmd, (image, 1), [copied, shown]);
        }
    }
}
