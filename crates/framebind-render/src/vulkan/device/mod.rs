//! The instance, the device and its queue, and [`HostBuffer`] for the ring and staging.

use std::ffi::CStr;
use std::ops::Range;
use std::ptr::NonNull;

use ash::{ext, google, khr, vk};

#[cfg(any(test, feature = "lab"))]
use super::select::pick_readback_memory;
use super::select::{check_api_version, choose_device, find_memory_type, requested_api_version};
use super::vk_err;
use crate::backend::RenderError;

mod loader;

const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";

/// What `VK_EXT_swapchain_maintenance1` needs from the instance.
const MAINTENANCE_INSTANCE_EXTENSIONS: [&CStr; 2] = [
    khr::get_surface_capabilities2::NAME,
    ext::surface_maintenance1::NAME,
];

fn lists_both_maintenance_extensions(listed: &[&CStr]) -> bool {
    MAINTENANCE_INSTANCE_EXTENSIONS
        .iter()
        .all(|wanted| listed.contains(wanted))
}

/// `VK_KHR_surface`, the platform's extensions and, with `pair`,
/// [`MAINTENANCE_INSTANCE_EXTENSIONS`]. Each name is there once.
fn instance_extension_names<'a>(platform: &[&'a CStr], pair: bool) -> Vec<&'a CStr> {
    let pair_names: &[&CStr] = if pair {
        &MAINTENANCE_INSTANCE_EXTENSIONS
    } else {
        &[]
    };
    let mut names: Vec<&CStr> = Vec::new();
    for &name in [khr::surface::NAME]
        .iter()
        .chain(platform)
        .chain(pair_names)
    {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

fn device_extension_names(
    present_fences: bool,
    incremental_present: bool,
    display_timing: bool,
) -> Vec<&'static CStr> {
    let mut names = vec![khr::swapchain::NAME];
    if present_fences {
        names.push(ext::swapchain_maintenance1::NAME);
    }
    if incremental_present {
        names.push(khr::incremental_present::NAME);
    }
    if display_timing {
        names.push(google::display_timing::NAME);
    }
    names
}

/// The extension has no feature to ask for, so being listed is enough.
fn incremental_present_available(wanted: bool, device_listed: &[&CStr]) -> bool {
    wanted && device_listed.contains(&khr::incremental_present::NAME)
}

/// The extension has no feature to ask for, so being listed is enough.
fn display_timing_available(wanted: bool, device_listed: &[&CStr]) -> bool {
    wanted && device_listed.contains(&google::display_timing::NAME)
}

/// `wanted` is whether the frame report is on, which alone reads occlusion queries.
fn precise_occlusion_available(wanted: bool, device_lists_feature: bool) -> bool {
    wanted && device_lists_feature
}

/// How a device takes the list of an image's view formats (`VkImageFormatListCreateInfo`). With it
/// the driver may keep an image compressed although its views have two formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormatLists {
    /// Not supported or not needed.
    Without,
    /// Core since Vulkan 1.2.
    Core,
    /// With `VK_KHR_image_format_list`.
    Extension,
}

impl FormatLists {
    /// `wanted` is whether the build has an image with two view formats, which only the glass pass
    /// makes.
    fn of(wanted: bool, version: u32, device_listed: &[&CStr]) -> Self {
        match wanted {
            true if version >= vk::API_VERSION_1_2 => FormatLists::Core,
            true if device_listed.contains(&khr::image_format_list::NAME) => FormatLists::Extension,
            _ => FormatLists::Without,
        }
    }

    /// The extension to enable.
    fn extension(self) -> Option<&'static CStr> {
        (self == FormatLists::Extension).then_some(khr::image_format_list::NAME)
    }
}

/// Whether to keep the instance that was made with the maintenance extensions, or to make one
/// without them.
fn keeps_maintenance_pair(instance_lists_pair: bool, qualifying_devices: usize) -> bool {
    instance_lists_pair && qualifying_devices > 0
}

/// `instance_pair` is whether the instance has [`MAINTENANCE_INSTANCE_EXTENSIONS`], `feature` the
/// device's `swapchainMaintenance1`.
fn present_fences_available(instance_pair: bool, device_listed: &[&CStr], feature: bool) -> bool {
    instance_pair && feature && device_listed.contains(&ext::swapchain_maintenance1::NAME)
}

/// A longer device name is cut.
pub(crate) const MAX_DEVICE_NAME_BYTES: usize = 64;

/// The device's name for a `key=value` log line. A space becomes `_`, and `=` and everything that
/// is not printable ASCII becomes `?`.
#[derive(Clone, Copy)]
pub(crate) struct DeviceName {
    bytes: [u8; MAX_DEVICE_NAME_BYTES],
    len: usize,
}

impl DeviceName {
    /// `raw` ends at the first NUL or at its own end.
    pub(crate) fn from_driver(raw: &[std::ffi::c_char]) -> Self {
        let mut bytes = [0u8; MAX_DEVICE_NAME_BYTES];
        let mut len = 0;
        for (slot, &c) in bytes.iter_mut().zip(raw) {
            // `c_char` is `i8` or `u8`, depending on the target.
            let byte = c.to_ne_bytes()[0];
            if byte == 0 {
                break;
            }
            *slot = match byte {
                b' ' => b'_',
                b'=' => b'?',
                0x21..=0x7e => byte,
                _ => b'?',
            };
            len += 1;
        }
        Self { bytes, len }
    }

    pub(crate) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).expect("only printable ASCII is stored")
    }
}

/// What lives as long as the surface.
pub(crate) struct Gpu {
    /// Keeps `libvulkan` loaded.
    _entry: ash::Entry,
    pub instance: ash::Instance,
    pub surface_fn: khr::surface::Instance,
    pub surface: vk::SurfaceKHR,
    pub physical: vk::PhysicalDevice,
    pub limits: vk::PhysicalDeviceLimits,
    pub memory_props: vk::PhysicalDeviceMemoryProperties,
    pub device: ash::Device,
    pub queue_family: u32,
    pub queue: vk::Queue,
    pub swapchain_fn: khr::swapchain::Device,
    /// `Some` only when present fences are enabled.
    pub swapchain_maintenance: Option<ext::swapchain_maintenance1::Device>,
    /// Whether `VK_KHR_incremental_present` is enabled.
    #[cfg(any(test, feature = "lab"))]
    pub incremental_present: bool,
    /// Whether `VK_GOOGLE_display_timing` is enabled.
    pub display_timing: bool,
    /// The version in use, at least 1.1.
    pub api_version: u32,
    /// Whether `occlusionQueryPrecise` is enabled.
    pub occlusion_precise: bool,
    /// Whether an image can be made with a list of its view formats.
    #[cfg_attr(
        not(any(test, feature = "glass")),
        expect(
            dead_code,
            reason = "only the glass pass has an image with two view formats"
        )
    )]
    pub format_lists: bool,
    /// The queue family's `timestampValidBits`, 0 when it has no timestamps.
    pub timestamp_valid_bits: u32,
    /// Nanoseconds per timestamp tick.
    pub timestamp_period_ns: f32,
    pub is_cpu: bool,
    pub device_name: DeviceName,
    /// Encoded in the vendor's own way.
    pub driver_version: u32,
}

impl Gpu {
    /// Loads Vulkan, makes an instance and a surface, and opens a device that can present to it.
    /// The three switches ask for what the device may not have. `Gpu` says what was enabled.
    ///
    /// # Safety
    /// `create_surface` returns a valid surface of the given instance, whose window outlives the
    /// `Gpu`.
    pub unsafe fn new(
        surface_extensions: &[&CStr],
        incremental_present: bool,
        display_timing: bool,
        occlusion_precise: bool,
        create_surface: impl FnOnce(
            &ash::Entry,
            &ash::Instance,
        ) -> ash::prelude::VkResult<vk::SurfaceKHR>,
    ) -> Result<Self, RenderError> {
        let entry = loader::load_entry()?;
        // SAFETY: the entry is loaded. `None` means Vulkan 1.0.
        let version = unsafe { entry.try_enumerate_instance_version() }
            .map_err(vk_err)?
            .unwrap_or(vk::API_VERSION_1_0);
        check_api_version(version)?;

        let (instance, instance_pair) = create_instance(&entry, version, surface_extensions)?;
        let surface_fn = khr::surface::Instance::new(&entry, &instance);
        let surface = match create_surface(&entry, &instance) {
            Ok(s) => s,
            Err(e) => {
                // SAFETY: nothing else was made from this instance.
                unsafe { instance.destroy_instance(None) };
                return Err(vk_err(e));
            }
        };
        // SAFETY: the instance and the surface are valid.
        let wanted = DeviceWants {
            loader_version: version,
            instance_pair,
            incremental_present,
            display_timing,
            occlusion_precise,
        };
        match unsafe { open_device(&instance, &surface_fn, surface, wanted) } {
            Ok(opened) => {
                let OpenedDevice {
                    physical,
                    queue_family,
                    device,
                    version: device_version,
                    timestamp_valid_bits,
                    present_fences,
                    #[cfg(any(test, feature = "lab"))]
                    incremental_present,
                    display_timing,
                    occlusion_precise,
                    format_lists,
                } = opened;
                // SAFETY: valid handles from the calls above.
                let (props, memory_props, queue) = unsafe {
                    (
                        instance.get_physical_device_properties(physical),
                        instance.get_physical_device_memory_properties(physical),
                        device.get_device_queue(queue_family, 0),
                    )
                };
                let swapchain_fn = khr::swapchain::Device::new(&instance, &device);
                let swapchain_maintenance = present_fences
                    .then(|| ext::swapchain_maintenance1::Device::new(&instance, &device));
                Ok(Self {
                    _entry: entry,
                    instance,
                    surface_fn,
                    surface,
                    physical,
                    limits: props.limits,
                    memory_props,
                    device,
                    queue_family,
                    queue,
                    swapchain_fn,
                    swapchain_maintenance,
                    #[cfg(any(test, feature = "lab"))]
                    incremental_present,
                    display_timing,
                    api_version: requested_api_version(version.min(device_version)),
                    occlusion_precise,
                    format_lists: format_lists != FormatLists::Without,
                    timestamp_valid_bits,
                    timestamp_period_ns: props.limits.timestamp_period,
                    is_cpu: props.device_type == vk::PhysicalDeviceType::CPU,
                    device_name: DeviceName::from_driver(&props.device_name),
                    driver_version: props.driver_version,
                })
            }
            Err(e) => {
                // SAFETY: no device exists, and nothing else uses the surface or the instance.
                unsafe {
                    surface_fn.destroy_surface(surface, None);
                    instance.destroy_instance(None);
                }
                Err(e)
            }
        }
    }

    /// Whether present fences are enabled.
    pub fn present_fences(&self) -> bool {
        self.swapchain_maintenance.is_some()
    }

    pub fn memory_type(&self, type_bits: u32, want: vk::MemoryPropertyFlags) -> Option<u32> {
        find_memory_type(type_bits, &self.memory_flags(), want.as_raw())
    }

    /// The property flags of each memory type.
    pub fn memory_flags(&self) -> Vec<u32> {
        let count = self.memory_props.memory_type_count as usize;
        let flags = self.memory_props.memory_types[..count.min(vk::MAX_MEMORY_TYPES)]
            .iter()
            .map(|t| t.property_flags.as_raw());
        #[cfg(all(test, target_os = "linux"))]
        let flags = flags.map(|flags| flags | super::headless::told_lazy_bits());
        flags.collect()
    }

    /// Keeps the Vulkan loader loaded until the process ends, for a backend that leaks its objects.
    pub fn keep_loader_loaded(&self) {
        std::mem::forget(self._entry.clone());
    }

    /// # Safety
    /// The device is idle, and everything made from it is destroyed.
    pub unsafe fn destroy(&mut self) {
        // SAFETY: this function's contract.
        unsafe {
            self.device.destroy_device(None);
            self.surface_fn.destroy_surface(self.surface, None);
            self.instance.destroy_instance(None);
        }
    }
}

/// Makes the instance. The second value is whether it has [`MAINTENANCE_INSTANCE_EXTENSIONS`].
///
/// The extensions must be chosen before a device can be asked whether it supports present fences.
/// So an instance with them is made first, and replaced by one without them when no device does.
fn create_instance(
    entry: &ash::Entry,
    version: u32,
    surface_extensions: &[&CStr],
) -> Result<(ash::Instance, bool), RenderError> {
    let listed = instance_lists_maintenance(entry);
    let probe = listed
        .then(|| make_instance(entry, version, surface_extensions, true).ok())
        .flatten();
    if let Some(probe) = probe {
        // SAFETY: `probe` is valid, has the extensions and is at least of version 1.1 (`Gpu::new`).
        let qualifying = unsafe { count_devices_with_present_fences(&probe) };
        if keeps_maintenance_pair(listed, qualifying) {
            return Ok((probe, true));
        }
        // SAFETY: nothing was made from the probe.
        unsafe { probe.destroy_instance(None) };
    }
    Ok((
        make_instance(entry, version, surface_extensions, false)?,
        false,
    ))
}

/// `pair` adds [`MAINTENANCE_INSTANCE_EXTENSIONS`]. Debug builds add the validation layer when it
/// is installed.
fn make_instance(
    entry: &ash::Entry,
    version: u32,
    surface_extensions: &[&CStr],
    pair: bool,
) -> Result<ash::Instance, RenderError> {
    let app = vk::ApplicationInfo::default()
        // The host does not pass the app's name in.
        .application_name(c"framebind-render")
        .api_version(requested_api_version(version));
    let extensions: Vec<_> = instance_extension_names(surface_extensions, pair)
        .iter()
        .map(|name| name.as_ptr())
        .collect();
    let layers = if cfg!(debug_assertions) && has_validation_layer(entry) {
        vec![VALIDATION_LAYER.as_ptr()]
    } else {
        Vec::new()
    };
    let info = vk::InstanceCreateInfo::default()
        .application_info(&app)
        .enabled_extension_names(&extensions)
        .enabled_layer_names(&layers);
    // SAFETY: `info` and its arrays outlive the call.
    let instance = unsafe { entry.create_instance(&info, None) }.map_err(|e| match e {
        vk::Result::ERROR_EXTENSION_NOT_PRESENT => RenderError::Unsupported("surface extension"),
        vk::Result::ERROR_INCOMPATIBLE_DRIVER => RenderError::Unsupported("vulkan 1.1"),
        e => vk_err(e),
    })?;
    Ok(instance)
}

/// # Safety
/// `instance` is valid, at least of version 1.1, and has [`MAINTENANCE_INSTANCE_EXTENSIONS`]
/// enabled.
unsafe fn count_devices_with_present_fences(instance: &ash::Instance) -> usize {
    // A failure counts as no device. The choice of the device reports it.
    // SAFETY: valid instance (caller).
    let physicals = unsafe { instance.enumerate_physical_devices() }.unwrap_or_default();
    let qualifies = |&pd: &vk::PhysicalDevice| {
        // SAFETY: `pd` came from this instance.
        unsafe {
            let props = instance.get_physical_device_properties(pd);
            let extensions = listed_extensions(instance, pd);
            let names = extension_names(&extensions);
            check_api_version(props.api_version).is_ok()
                && names.contains(&khr::swapchain::NAME)
                && device_gives_present_fences(instance, pd, true, &names)
        }
    };
    physicals.iter().filter(|pd| qualifies(pd)).count()
}

/// The extensions `pd` lists, none when the query fails.
///
/// # Safety
/// `instance` and `pd` are valid.
unsafe fn listed_extensions(
    instance: &ash::Instance,
    pd: vk::PhysicalDevice,
) -> Vec<vk::ExtensionProperties> {
    // SAFETY: valid instance and device (caller).
    unsafe { instance.enumerate_device_extension_properties(pd) }.unwrap_or_default()
}

fn extension_names(properties: &[vk::ExtensionProperties]) -> Vec<&CStr> {
    properties
        .iter()
        .filter_map(|p| p.extension_name_as_c_str().ok())
        .collect()
}

/// A failed query counts as not listed.
fn instance_lists_maintenance(entry: &ash::Entry) -> bool {
    // SAFETY: the entry is loaded.
    let properties =
        unsafe { entry.enumerate_instance_extension_properties(None) }.unwrap_or_default();
    lists_both_maintenance_extensions(&extension_names(&properties))
}

fn has_validation_layer(entry: &ash::Entry) -> bool {
    // SAFETY: the entry is loaded.
    unsafe { entry.enumerate_instance_layer_properties() }
        .unwrap_or_default()
        .iter()
        .any(|l| l.layer_name_as_c_str() == Ok(VALIDATION_LAYER))
}

/// A device, with what is enabled on it.
struct OpenedDevice {
    physical: vk::PhysicalDevice,
    /// It can draw and present.
    queue_family: u32,
    device: ash::Device,
    /// The version the device reports.
    version: u32,
    timestamp_valid_bits: u32,
    present_fences: bool,
    #[cfg(any(test, feature = "lab"))]
    incremental_present: bool,
    display_timing: bool,
    occlusion_precise: bool,
    format_lists: FormatLists,
}

/// What the backend asks for, if the device has it.
#[derive(Clone, Copy)]
struct DeviceWants {
    /// The newest version the loader supports.
    loader_version: u32,
    /// The instance has [`MAINTENANCE_INSTANCE_EXTENSIONS`].
    instance_pair: bool,
    incremental_present: bool,
    display_timing: bool,
    occlusion_precise: bool,
}

/// A physical device that can present, with what would be enabled on it.
struct Candidate {
    physical: vk::PhysicalDevice,
    kind: vk::PhysicalDeviceType,
    queue_family: u32,
    timestamp_valid_bits: u32,
    version: u32,
    present_fences: bool,
    incremental_present: bool,
    display_timing: bool,
    occlusion_precise: bool,
    format_lists: FormatLists,
}

/// The feature is asked for only when the extension is listed, as its structure belongs to the
/// extension.
///
/// # Safety
/// `instance` and `pd` are valid, and the instance is at least of version 1.1.
unsafe fn device_gives_present_fences(
    instance: &ash::Instance,
    pd: vk::PhysicalDevice,
    instance_pair: bool,
    listed: &[&CStr],
) -> bool {
    if !instance_pair || !listed.contains(&ext::swapchain_maintenance1::NAME) {
        return false;
    }
    let mut maintenance = vk::PhysicalDeviceSwapchainMaintenance1FeaturesEXT::default();
    {
        let mut features = vk::PhysicalDeviceFeatures2::default().push_next(&mut maintenance);
        // SAFETY: valid instance and device (caller), and the device lists the extension of the
        // chained structure.
        unsafe { instance.get_physical_device_features2(pd, &mut features) };
    }
    present_fences_available(
        instance_pair,
        listed,
        maintenance.swapchain_maintenance1 == vk::TRUE,
    )
}

/// Opens the best device that can present to `surface` ([`choose_device`]), with what it has of
/// `wanted`.
///
/// # Safety
/// `instance` and `surface` must be valid.
unsafe fn open_device(
    instance: &ash::Instance,
    surface_fn: &khr::surface::Instance,
    surface: vk::SurfaceKHR,
    wanted: DeviceWants,
) -> Result<OpenedDevice, RenderError> {
    // SAFETY: valid instance (caller).
    let physicals = unsafe { instance.enumerate_physical_devices() }.map_err(vk_err)?;
    let mut candidates: Vec<Candidate> = physicals
        .into_iter()
        // SAFETY: `pd` came from this instance.
        .filter_map(|pd| unsafe { candidate_for(instance, surface_fn, surface, wanted, pd) })
        .collect();
    let ranked: Vec<_> = candidates.iter().map(|c| (c.kind, c.version)).collect();
    let chosen = choose_device(&ranked).ok_or(RenderError::Unsupported(
        "no vulkan 1.1 device that can present",
    ))?;
    let candidate = candidates.swap_remove(chosen);
    // SAFETY: the candidate's device came from this instance.
    unsafe { create_device(instance, candidate) }
}

/// `None` when `pd` is older than Vulkan 1.1, has no swapchain, or has no queue family that can
/// draw and present to `surface`.
///
/// # Safety
/// `instance`, `surface` and `pd` are valid.
unsafe fn candidate_for(
    instance: &ash::Instance,
    surface_fn: &khr::surface::Instance,
    surface: vk::SurfaceKHR,
    wanted: DeviceWants,
    pd: vk::PhysicalDevice,
) -> Option<Candidate> {
    // SAFETY: valid instance and device (caller).
    let props = unsafe { instance.get_physical_device_properties(pd) };
    check_api_version(props.api_version).ok()?;
    // SAFETY: as above.
    let extensions = unsafe { listed_extensions(instance, pd) };
    let listed = extension_names(&extensions);
    if !listed.contains(&khr::swapchain::NAME) {
        return None;
    }
    // SAFETY: as above.
    let families = unsafe { instance.get_physical_device_queue_family_properties(pd) };
    let (queue_family, timestamp_valid_bits) =
        (0u32..).zip(families.iter()).find_map(|(i, f)| {
            let graphics = f.queue_flags.contains(vk::QueueFlags::GRAPHICS);
            // SAFETY: valid device, family index and surface.
            let present = unsafe { surface_fn.get_physical_device_surface_support(pd, i, surface) };
            (graphics && present == Ok(true)).then_some((i, f.timestamp_valid_bits))
        })?;
    // SAFETY: valid instance and device (caller). `Gpu::new` checked that the version is at least
    // 1.1.
    let present_fences =
        unsafe { device_gives_present_fences(instance, pd, wanted.instance_pair, &listed) };
    // SAFETY: valid instance and device (caller).
    let features = unsafe { instance.get_physical_device_features(pd) };
    Some(Candidate {
        physical: pd,
        kind: props.device_type,
        queue_family,
        timestamp_valid_bits,
        version: props.api_version,
        present_fences,
        incremental_present: incremental_present_available(wanted.incremental_present, &listed),
        display_timing: display_timing_available(wanted.display_timing, &listed),
        occlusion_precise: precise_occlusion_available(
            wanted.occlusion_precise,
            features.occlusion_query_precise == vk::TRUE,
        ),
        format_lists: FormatLists::of(
            cfg!(any(test, feature = "glass")),
            requested_api_version(wanted.loader_version.min(props.api_version)),
            &listed,
        ),
    })
}

/// # Safety
/// The candidate's device came from `instance`.
unsafe fn create_device(
    instance: &ash::Instance,
    candidate: Candidate,
) -> Result<OpenedDevice, RenderError> {
    let priorities = [1.0];
    let queues = [vk::DeviceQueueCreateInfo::default()
        .queue_family_index(candidate.queue_family)
        .queue_priorities(&priorities)];
    let extensions: Vec<_> = device_extension_names(
        candidate.present_fences,
        candidate.incremental_present,
        candidate.display_timing,
    )
    .iter()
    .copied()
    .chain(candidate.format_lists.extension())
    .map(CStr::as_ptr)
    .collect();
    let mut maintenance =
        vk::PhysicalDeviceSwapchainMaintenance1FeaturesEXT::default().swapchain_maintenance1(true);
    // The only core feature the backend uses.
    let features =
        vk::PhysicalDeviceFeatures::default().occlusion_query_precise(candidate.occlusion_precise);
    let mut info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queues)
        .enabled_features(&features);
    if candidate.present_fences {
        info = info.push_next(&mut maintenance);
    }
    let info = info.enabled_extension_names(&extensions);
    // SAFETY: `info` and its arrays outlive the call, and the physical device is valid (caller).
    let device =
        unsafe { instance.create_device(candidate.physical, &info, None) }.map_err(vk_err)?;
    Ok(OpenedDevice {
        physical: candidate.physical,
        queue_family: candidate.queue_family,
        device,
        version: candidate.version,
        timestamp_valid_bits: candidate.timestamp_valid_bits,
        present_fences: candidate.present_fences,
        #[cfg(any(test, feature = "lab"))]
        incremental_present: candidate.incremental_present,
        display_timing: candidate.display_timing,
        occlusion_precise: candidate.occlusion_precise,
        format_lists: candidate.format_lists,
    })
}

/// A buffer in host-visible memory that stays mapped.
pub(crate) struct HostBuffer {
    pub buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    mapped: NonNull<u8>,
    pub size: u64,
    /// Whether the memory is `HOST_COHERENT`, which only a readback buffer may not be. Without it a
    /// read needs [`HostBuffer::invalidate`] first, and a write needs a flush.
    coherent: bool,
}

// SAFETY: the buffer owns its mapping, which is not tied to a thread, and writes it only through
// `&mut self`.
unsafe impl Send for HostBuffer {}

impl HostBuffer {
    /// Owns nothing. Destroying it does nothing.
    pub fn null() -> Self {
        Self {
            buffer: vk::Buffer::null(),
            memory: vk::DeviceMemory::null(),
            mapped: NonNull::dangling(),
            size: 0,
            coherent: true,
        }
    }

    /// For what the CPU writes, in coherent memory.
    pub fn new(gpu: &Gpu, size: u64, usage: vk::BufferUsageFlags) -> Result<Self, RenderError> {
        let host = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        Self::create(gpu, size, usage, |bits| {
            gpu.memory_type(bits, host).map(|index| (index, true))
        })
    }

    /// For what the CPU reads, in cached memory where the device has it. Call
    /// [`HostBuffer::invalidate`] before a read.
    #[cfg(any(test, feature = "lab"))]
    pub fn new_for_readback(
        gpu: &Gpu,
        size: u64,
        usage: vk::BufferUsageFlags,
    ) -> Result<Self, RenderError> {
        Self::create(gpu, size, usage, |bits| {
            pick_readback_memory(bits, &gpu.memory_flags())
        })
    }

    /// `pick` gets the buffer's allowed memory types and returns the one to use, and whether it is
    /// coherent.
    fn create(
        gpu: &Gpu,
        size: u64,
        usage: vk::BufferUsageFlags,
        pick: impl FnOnce(u32) -> Option<(u32, bool)>,
    ) -> Result<Self, RenderError> {
        let d = &gpu.device;
        let info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        // SAFETY: valid device and create info.
        let buffer = unsafe { d.create_buffer(&info, None) }.map_err(vk_err)?;
        // SAFETY: valid device. The memory type is one the buffer allows.
        let made = unsafe {
            (|| {
                let req = d.get_buffer_memory_requirements(buffer);
                let (type_index, coherent) = pick(req.memory_type_bits)
                    .ok_or(RenderError::Unsupported("host-visible memory"))?;
                let alloc = vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(type_index);
                let memory = d.allocate_memory(&alloc, None).map_err(vk_err)?;
                let mapped = d.bind_buffer_memory(buffer, memory, 0).and_then(|()| {
                    d.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty())
                });
                match mapped.map(|p| NonNull::new(p.cast::<u8>())) {
                    Ok(Some(p)) => Ok((memory, p, coherent)),
                    Ok(None) => {
                        d.free_memory(memory, None);
                        Err(RenderError::Unsupported("memory mapping"))
                    }
                    Err(e) => {
                        d.free_memory(memory, None);
                        Err(vk_err(e))
                    }
                }
            })()
        };
        match made {
            Ok((memory, mapped, coherent)) => Ok(Self {
                buffer,
                memory,
                mapped,
                size,
                coherent,
            }),
            Err(e) => {
                // SAFETY: nothing uses the buffer.
                unsafe { d.destroy_buffer(buffer, None) };
                Err(e)
            }
        }
    }

    /// Copies `bytes` to `offset`. Panics when the range does not lie inside the buffer.
    ///
    /// # Safety
    /// No unfinished submission reads the range.
    pub unsafe fn write(&mut self, offset: u64, bytes: &[u8]) {
        let end = offset.checked_add(bytes.len() as u64);
        assert!(
            end.is_some_and(|e| e <= self.size),
            "host buffer write out of bounds"
        );
        // SAFETY: the range is inside the mapping, which `&mut self` makes ours. No submission
        // reads it (caller), and `bytes` cannot overlap device memory.
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                self.mapped.as_ptr().add(offset as usize),
                bytes.len(),
            );
        }
    }

    /// Zeroes the whole mapping, which may hold glyphs and their positions.
    ///
    /// # Safety
    /// No unfinished submission reads the buffer.
    unsafe fn wipe(&mut self) {
        // This can take a few milliseconds after a large upload, but it happens only when a buffer
        // is destroyed.
        // SAFETY: this function's contract.
        unsafe { self.wipe_front(self.size) };
    }

    /// Zeroes the first `len` bytes, or all when there are fewer.
    ///
    /// # Safety
    /// No unfinished submission reads them.
    pub(super) unsafe fn wipe_front(&mut self, len: u64) {
        // SAFETY: the range is inside the mapping, and the rest is this function's contract.
        unsafe { self.wipe_range(0..len.min(self.size)) };
    }

    /// Zeroes `range`. A reversed range is empty.
    ///
    /// # Panics
    /// When the range ends past the buffer.
    ///
    /// # Safety
    /// No unfinished submission reads the range.
    pub(super) unsafe fn wipe_range(&mut self, range: Range<u64>) {
        assert!(range.end <= self.size, "host buffer wipe out of bounds");
        let start = range.start.min(range.end);
        let len = (range.end - start) as usize;
        // SAFETY: the range is inside the mapping, which `&mut self` makes ours, and no submission
        // reads it (caller). The dangling pointer of a null buffer is valid for 0 bytes.
        let mapping = unsafe {
            std::slice::from_raw_parts_mut(self.mapped.as_ptr().add(start as usize), len)
        };
        // Volatile writes, which the compiler cannot drop.
        crate::backend::wipe(mapping);
    }

    /// Makes what the device wrote visible to the host.
    ///
    /// # Safety
    /// `d` is the buffer's device, and the last submission that wrote the buffer has finished.
    #[cfg(any(test, feature = "lab"))]
    pub(super) unsafe fn invalidate(&self, d: &ash::Device) -> Result<(), vk::Result> {
        if self.coherent || self.size == 0 {
            return Ok(());
        }
        // The whole allocation is valid for any `nonCoherentAtomSize`.
        let range = vk::MappedMemoryRange::default()
            .memory(self.memory)
            .offset(0)
            .size(vk::WHOLE_SIZE);
        // SAFETY: the memory belongs to `d` and is mapped, and the device's writes are finished
        // (caller).
        unsafe { d.invalidate_mapped_memory_ranges(&[range]) }
    }

    /// The whole mapping.
    ///
    /// # Safety
    /// The last submission that wrote the buffer has finished and ended with a barrier to
    /// `HOST_READ`. Memory that is not coherent was invalidated after that.
    #[cfg(any(test, feature = "lab"))]
    pub(super) unsafe fn read(&self) -> &[u8] {
        // SAFETY: the mapping has `size` bytes. The host writes it only through `&mut self`, and
        // the device does not (caller).
        unsafe { std::slice::from_raw_parts(self.mapped.as_ptr(), self.size as usize) }
    }

    #[cfg(test)]
    pub(super) fn bytes(&self) -> &[u8] {
        // SAFETY: the buffer of a test is plain memory (`over`), which no submission writes.
        unsafe { self.read() }
    }

    /// A buffer over plain memory. It must not be destroyed.
    ///
    /// # Safety
    /// `memory` outlives the buffer, and nothing else uses it meanwhile.
    #[cfg(test)]
    pub(super) unsafe fn over(memory: &mut [u8]) -> Self {
        let size = memory.len() as u64;
        Self {
            buffer: vk::Buffer::null(),
            memory: vk::DeviceMemory::null(),
            mapped: NonNull::from(memory).cast(),
            size,
            coherent: true,
        }
    }

    /// Wipes the buffer first, since the driver may hand its memory to anyone.
    ///
    /// # Safety
    /// The GPU is done with the buffer.
    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        // SAFETY: the GPU is done with the buffer (caller).
        unsafe { self.wipe() };
        if !self.coherent && self.size > 0 {
            let range = vk::MappedMemoryRange::default()
                .memory(self.memory)
                .offset(0)
                .size(vk::WHOLE_SIZE);
            // Otherwise the zeros may stay in the CPU cache, and be written back when the memory
            // has a new owner.
            // SAFETY: the memory belongs to `device`, is mapped, and was just written.
            let flushed = unsafe { device.flush_mapped_memory_ranges(&[range]) };
            debug_assert!(flushed.is_ok(), "flushing the wiped readback buffer failed");
        }
        // A later wipe or destroy touches nothing.
        self.mapped = NonNull::dangling();
        self.size = 0;
        // SAFETY: the GPU is done with the buffer (caller). Freeing the memory unmaps it, and null
        // handles are ignored.
        unsafe {
            device.destroy_buffer(self.buffer, None);
            device.free_memory(self.memory, None);
        }
    }
}

#[cfg(test)]
mod tests;
