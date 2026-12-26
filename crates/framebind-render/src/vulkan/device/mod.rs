//! Instance, physical-device choice, logical device and queue, plus the
//! small host-visible buffer helper the ring and staging buffers share.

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

/// The instance extensions the EXT form of swapchain maintenance needs besides the device's:
/// `VK_EXT_swapchain_maintenance1` requires `VK_EXT_surface_maintenance1`, which requires
/// `VK_KHR_get_surface_capabilities2`. The KHR form needs a newer `ash`, so its names enable
/// nothing here.
const MAINTENANCE_INSTANCE_EXTENSIONS: [&CStr; 2] = [
    khr::get_surface_capabilities2::NAME,
    ext::surface_maintenance1::NAME,
];

/// Whether `listed` (the instance's extension names) has both of
/// [`MAINTENANCE_INSTANCE_EXTENSIONS`].
fn lists_both_maintenance_extensions(listed: &[&CStr]) -> bool {
    MAINTENANCE_INSTANCE_EXTENSIONS
        .iter()
        .all(|wanted| listed.contains(wanted))
}

/// The instance extensions to enable: `VK_KHR_surface`, the platform's surface extensions
/// (`platform`), and with `pair` the two of [`MAINTENANCE_INSTANCE_EXTENSIONS`], each name once
/// in that order: a platform list that repeats a name, or names `VK_KHR_surface` or one of the
/// pair, enables it once.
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

/// The device extensions to enable: `VK_KHR_swapchain`, with `present_fences` the maintenance
/// extension too, with `incremental_present` `VK_KHR_incremental_present`, and with
/// `display_timing` `VK_GOOGLE_display_timing`. With none of them the list is the one the device
/// always got.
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

/// Whether the incremental present extension is on for a device: the backend asked for it
/// (`wanted`, from [`super::partial::incremental_present_choice`]) and the device lists
/// `VK_KHR_incremental_present`. It has no feature structure and no instance extension, so those
/// two facts are all there is; when not asked for, nothing is enabled and a present passes no
/// region.
fn incremental_present_available(wanted: bool, device_listed: &[&CStr]) -> bool {
    wanted && device_listed.contains(&khr::incremental_present::NAME)
}

/// Whether `VK_GOOGLE_display_timing` is on for a device: the backend asked for it (`wanted`,
/// from [`super::choices::BackendChoices::present_timing`]) and the device lists it. It has no
/// feature structure and no instance extension; when not asked for, nothing is enabled and a
/// present passes no time.
fn display_timing_available(wanted: bool, device_listed: &[&CStr]) -> bool {
    wanted && device_listed.contains(&google::display_timing::NAME)
}

/// Whether `occlusionQueryPrecise` is on for a device: the frame report is on (`wanted`; only the
/// report reads occlusion queries) and the device lists the feature. With the report off the
/// device is made with no core feature enabled, as it always was.
fn precise_occlusion_available(wanted: bool, device_lists_feature: bool) -> bool {
    wanted && device_lists_feature
}

/// How a device takes the list of the formats an image's views have (`VkImageFormatListCreateInfo`), by
/// which its driver may keep such an image compressed: core from Vulkan 1.2 on, and before it an extension
/// to enable where the device lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormatLists {
    /// Not at all, or nobody asked: an image is made with no list.
    Without,
    /// With nothing to enable.
    Core,
    /// With `VK_KHR_image_format_list` enabled.
    Extension,
}

impl FormatLists {
    /// What a device of `version` gives, when the build has an image with two view formats (`wanted`: the
    /// glass pass's page).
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

/// Whether the instance made with the maintenance pair is kept: it lists both extensions and at
/// least one physical device gives present fences. Otherwise it is made again without the pair.
fn keeps_maintenance_pair(instance_lists_pair: bool, qualifying_devices: usize) -> bool {
    instance_lists_pair && qualifying_devices > 0
}

/// Whether present fences are on for a device: the instance has both extensions enabled
/// (`instance_pair`), the device lists `VK_EXT_swapchain_maintenance1` and its feature
/// `swapchainMaintenance1` reads true. Fewer than all of them is today's backend: nothing
/// is enabled on the device and every command is the one recorded without fences.
fn present_fences_available(instance_pair: bool, device_listed: &[&CStr], feature: bool) -> bool {
    instance_pair && feature && device_listed.contains(&ext::swapchain_maintenance1::NAME)
}

/// The most bytes of the device's name that [`DeviceName`] keeps (the driver's own limit is
/// 256, `VK_MAX_PHYSICAL_DEVICE_NAME_SIZE`). A longer name is cut here.
pub(crate) const MAX_DEVICE_NAME_BYTES: usize = 64;

/// `VkPhysicalDeviceProperties::deviceName` made safe to log: a hardware name, not user data.
/// Printable ASCII is kept, a space becomes `_` (so the name is one word of a log line), `=`
/// becomes `?` (the log line is `key=value`, so a name cannot read like `gpu=a=b`), and any
/// other byte becomes `?`; the name ends at the first NUL, at the end of the driver's array, or
/// after [`MAX_DEVICE_NAME_BYTES`] bytes. Fixed storage, no heap.
#[derive(Clone, Copy)]
pub(crate) struct DeviceName {
    bytes: [u8; MAX_DEVICE_NAME_BYTES],
    len: usize,
}

impl DeviceName {
    /// The name the driver wrote into `raw` (a NUL-terminated string in a fixed array).
    pub(crate) fn from_driver(raw: &[std::ffi::c_char]) -> Self {
        let mut bytes = [0u8; MAX_DEVICE_NAME_BYTES];
        let mut len = 0;
        for (slot, &c) in bytes.iter_mut().zip(raw) {
            // A C char is `i8` or `u8` by target; its bytes are the same either way.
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

    /// The sanitised name.
    pub(crate) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).expect("only printable ASCII is stored")
    }
}

/// Everything that lives as long as the surface: created once, destroyed in
/// [`Gpu::destroy`].
pub(crate) struct Gpu {
    /// Kept alive because it owns the loaded `libvulkan`; on Windows the loader is never freed
    /// (`loader`).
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
    /// The loader of `VK_EXT_swapchain_maintenance1`, `Some` only when present fences are on:
    /// both instance extensions, the device extension and its feature were all there and
    /// enabled ([`present_fences_available`]). `None` is today's backend.
    pub swapchain_maintenance: Option<ext::swapchain_maintenance1::Device>,
    /// Whether the device was made with `VK_KHR_incremental_present` enabled
    /// ([`incremental_present_available`]): the backend asked for it and the device lists it. A
    /// present may chain a `VkPresentRegionsKHR` only when this is true.
    #[cfg(any(test, feature = "lab"))]
    pub incremental_present: bool,
    /// Whether the device was made with `VK_GOOGLE_display_timing` enabled
    /// ([`display_timing_available`]): the backend asked for it and the device lists it. A
    /// present may chain a `VkPresentTimesInfoGOOGLE` only when this is true.
    pub display_timing: bool,
    /// The Vulkan version in use: the newest that the loader, the device and
    /// this backend all support (at least 1.1).
    pub api_version: u32,
    /// Whether the device was made with `occlusionQueryPrecise` enabled: the frame report is on
    /// and the device lists the feature. An occlusion query may carry the precise bit only when
    /// this is true.
    pub occlusion_precise: bool,
    /// Whether an image may be made with the list of its views' formats ([`FormatLists`]).
    #[cfg_attr(
        not(any(test, feature = "glass")),
        expect(
            dead_code,
            reason = "only the glass pass has an image with two view formats"
        )
    )]
    pub format_lists: bool,
    /// The draw queue family's `timestampValidBits`; 0 when its queues cannot write timestamps.
    pub timestamp_valid_bits: u32,
    /// Nanoseconds one timestamp tick lasts (`limits.timestampPeriod`).
    pub timestamp_period_ns: f32,
    /// Whether the device is a CPU, from `VkPhysicalDeviceProperties::deviceType`.
    pub is_cpu: bool,
    /// The device's name, from `VkPhysicalDeviceProperties::deviceName`.
    pub device_name: DeviceName,
    /// `VkPhysicalDeviceProperties::driverVersion`: its encoding is the vendor's own.
    pub driver_version: u32,
    /// `VkPhysicalDeviceProperties::vendorID`. Kept as a device fact; no log line prints it.
    #[expect(dead_code, reason = "no log line or report prints the vendor id")]
    pub vendor_id: u32,
}

impl Gpu {
    /// Loads Vulkan, creates an instance of the newest version both the loader
    /// and this backend support (at least 1.1) with `VK_KHR_surface` and the platform's
    /// `surface_extensions` enabled ([`instance_extension_names`]), lets
    /// `create_surface` make the window surface, then picks a device that can
    /// draw and present to it. With `incremental_present` the device is made with
    /// `VK_KHR_incremental_present` when it lists it ([`incremental_present_available`]); with
    /// `display_timing` it is made with `VK_GOOGLE_display_timing` when it lists it
    /// ([`display_timing_available`]); with `occlusion_precise` (the frame report is on) it is made with `occlusionQueryPrecise` when
    /// it lists it ([`precise_occlusion_available`]), and with no core feature otherwise.
    ///
    /// # Safety
    /// `create_surface` must return a valid surface for the given instance
    /// whose native window outlives the returned `Gpu`.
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
        // SAFETY: plain query on a loaded entry; `None` means Vulkan 1.0.
        let version = unsafe { entry.try_enumerate_instance_version() }
            .map_err(vk_err)?
            .unwrap_or(vk::API_VERSION_1_0);
        check_api_version(version)?;

        let (instance, instance_pair) = create_instance(&entry, version, surface_extensions)?;
        let surface_fn = khr::surface::Instance::new(&entry, &instance);
        let surface = match create_surface(&entry, &instance) {
            Ok(s) => s,
            Err(e) => {
                // SAFETY: nothing else was created from this instance.
                unsafe { instance.destroy_instance(None) };
                return Err(vk_err(e));
            }
        };
        // SAFETY: instance and surface are valid; on error both are destroyed
        // here and never used again.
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
                // The loader exists only when the device was made with the extension enabled.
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
                    vendor_id: props.vendor_id,
                })
            }
            Err(e) => {
                // SAFETY: no device exists; destroy in reverse creation order.
                unsafe {
                    surface_fn.destroy_surface(surface, None);
                    instance.destroy_instance(None);
                }
                Err(e)
            }
        }
    }

    /// Whether present fences are on for this device ([`present_fences_available`]).
    pub fn present_fences(&self) -> bool {
        self.swapchain_maintenance.is_some()
    }

    pub fn memory_type(&self, type_bits: u32, want: vk::MemoryPropertyFlags) -> Option<u32> {
        find_memory_type(type_bits, &self.memory_flags(), want.as_raw())
    }

    /// The property flags of each of the device's memory types, as raw bits; one `Vec`.
    pub fn memory_flags(&self) -> Vec<u32> {
        let count = self.memory_props.memory_type_count as usize;
        let flags = self.memory_props.memory_types[..count.min(vk::MAX_MEMORY_TYPES)]
            .iter()
            .map(|t| t.property_flags.as_raw());
        #[cfg(all(test, target_os = "linux"))]
        let flags = flags.map(|flags| flags | super::headless::told_lazy_bits());
        flags.collect()
    }

    /// Keeps the Vulkan loader loaded for the rest of the process, for a backend whose objects
    /// are leaked because a submission may still run in the driver: a clone of the entry,
    /// forgotten, holds the library (on Windows the loader is never freed in any case).
    pub fn keep_loader_loaded(&self) {
        std::mem::forget(self._entry.clone());
    }

    /// # Safety
    /// The device must be idle and every child object already destroyed.
    pub unsafe fn destroy(&mut self) {
        // SAFETY: guaranteed by the caller; reverse creation order.
        unsafe {
            self.device.destroy_device(None);
            self.surface_fn.destroy_surface(self.surface, None);
            self.instance.destroy_instance(None);
        }
    }
}

/// An instance of the newest version both `version` (the loader's) and this backend support,
/// with `VK_KHR_surface` and `surface_extensions` enabled, and the validation layer in a debug
/// build when it is installed.
/// The second value is true when the instance also has both of
/// [`MAINTENANCE_INSTANCE_EXTENSIONS`] enabled. An instance extension is chosen before a
/// physical device can be asked about its own, and no surface is needed to ask, so an instance
/// that lists the pair is first made with it as a probe: it is kept only when a physical device
/// gives present fences ([`keeps_maintenance_pair`]), and otherwise destroyed and made again
/// without the pair, so a device that cannot use them enables nothing extra. The probe assumes
/// the device that draws is the one it found; a second GPU that qualifies while the chosen one
/// does not leaves the pair enabled and unused. Its price is one more instance creation and one
/// round of device queries at start, on a phone whose instance lists the pair.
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
        // SAFETY: `probe` is valid and its version is at least 1.1 (the loader's, which
        // `Gpu::new` checked).
        let qualifying = unsafe { count_devices_with_present_fences(&probe) };
        if keeps_maintenance_pair(listed, qualifying) {
            return Ok((probe, true));
        }
        // SAFETY: nothing was created from the probe.
        unsafe { probe.destroy_instance(None) };
    }
    Ok((
        make_instance(entry, version, surface_extensions, false)?,
        false,
    ))
}

/// An instance as [`create_instance`] describes, with the maintenance pair enabled when `pair`.
fn make_instance(
    entry: &ash::Entry,
    version: u32,
    surface_extensions: &[&CStr],
    pair: bool,
) -> Result<ash::Instance, RenderError> {
    let app = vk::ApplicationInfo::default()
        // The renderer's own name, not the app's: the host does not pass the app's in.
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
    // SAFETY: `info` and the name arrays it points to outlive the call.
    let instance = unsafe { entry.create_instance(&info, None) }.map_err(|e| match e {
        vk::Result::ERROR_EXTENSION_NOT_PRESENT => RenderError::Unsupported("surface extension"),
        vk::Result::ERROR_INCOMPATIBLE_DRIVER => RenderError::Unsupported("vulkan 1.1"),
        e => vk_err(e),
    })?;
    Ok(instance)
}

/// How many physical devices of `instance` give present fences: Vulkan 1.1 or newer,
/// `VK_KHR_swapchain`, and [`device_gives_present_fences`] (the instance has the pair enabled).
///
/// # Safety
/// `instance` is valid, of Vulkan 1.1 or newer, with the maintenance pair enabled.
unsafe fn count_devices_with_present_fences(instance: &ash::Instance) -> usize {
    // A failed enumeration reads as no device: the instance is made again without the pair, and
    // the device choice reports the failure itself.
    // SAFETY: valid instance (caller).
    let physicals = unsafe { instance.enumerate_physical_devices() }.unwrap_or_default();
    let qualifies = |&pd: &vk::PhysicalDevice| {
        // SAFETY: `pd` came from this instance, which is valid (caller).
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

/// The extensions `pd` lists; none when the query fails.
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

/// The names in `properties`.
fn extension_names(properties: &[vk::ExtensionProperties]) -> Vec<&CStr> {
    properties
        .iter()
        .filter_map(|p| p.extension_name_as_c_str().ok())
        .collect()
}

/// Whether the instance lists both of [`MAINTENANCE_INSTANCE_EXTENSIONS`]. A failed query reads
/// as not listed: today's instance.
fn instance_lists_maintenance(entry: &ash::Entry) -> bool {
    // SAFETY: plain query on a loaded entry.
    let properties =
        unsafe { entry.enumerate_instance_extension_properties(None) }.unwrap_or_default();
    let names: Vec<&CStr> = properties
        .iter()
        .filter_map(|p| p.extension_name_as_c_str().ok())
        .collect();
    lists_both_maintenance_extensions(&names)
}

fn has_validation_layer(entry: &ash::Entry) -> bool {
    // SAFETY: plain query on a loaded entry.
    unsafe { entry.enumerate_instance_layer_properties() }
        .unwrap_or_default()
        .iter()
        .any(|l| l.layer_name_as_c_str() == Ok(VALIDATION_LAYER))
}

/// A device that was opened, with what the choice learned about it.
struct OpenedDevice {
    physical: vk::PhysicalDevice,
    /// The draw and present queue family.
    queue_family: u32,
    device: ash::Device,
    /// The version the device reports.
    version: u32,
    /// The queue family's `timestampValidBits`.
    timestamp_valid_bits: u32,
    /// The device was made with `VK_EXT_swapchain_maintenance1` and its feature enabled.
    present_fences: bool,
    /// The device was made with `VK_KHR_incremental_present`.
    #[cfg(any(test, feature = "lab"))]
    incremental_present: bool,
    /// The device was made with `VK_GOOGLE_display_timing`.
    display_timing: bool,
    /// The device was made with `occlusionQueryPrecise` enabled.
    occlusion_precise: bool,
    /// How the device takes a list of view formats.
    format_lists: FormatLists,
}

/// What the backend asks of the device beyond drawing and presenting.
#[derive(Clone, Copy)]
struct DeviceWants {
    /// The newest version the loader gives, which a device's own cannot pass.
    loader_version: u32,
    /// Both maintenance instance extensions are enabled on the instance.
    instance_pair: bool,
    /// The backend asked for an incremental present.
    incremental_present: bool,
    /// The backend asked for present times.
    display_timing: bool,
    /// The frame report is on, which is the only reader of occlusion queries.
    occlusion_precise: bool,
}

/// What [`open_device`] picked before it makes the device.
struct Candidate {
    physical: vk::PhysicalDevice,
    /// `VkPhysicalDeviceProperties::deviceType`, which ranks before the version.
    kind: vk::PhysicalDeviceType,
    queue_family: u32,
    timestamp_valid_bits: u32,
    version: u32,
    present_fences: bool,
    incremental_present: bool,
    display_timing: bool,
    /// The frame report is on and the device lists `occlusionQueryPrecise`, which the device is
    /// then made with.
    occlusion_precise: bool,
    format_lists: FormatLists,
}

/// Whether `pd` can give present fences: it lists the device extension, and its feature reads
/// true ([`present_fences_available`]). The feature is asked only for a device that lists the
/// extension, since its structure belongs to it.
///
/// # Safety
/// `instance` and `pd` are valid, and the instance is of Vulkan 1.1 or newer.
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
        // SAFETY: valid instance and device (caller); the structure is chained only because the
        // device lists the extension it belongs to.
        unsafe { instance.get_physical_device_features2(pd, &mut features) };
    }
    present_fences_available(
        instance_pair,
        listed,
        maintenance.swapchain_maintenance1 == vk::TRUE,
    )
}

/// Among the Vulkan 1.1+ devices with a queue family that can both draw and
/// present to `surface` and with `VK_KHR_swapchain`, opens the one [`choose_device`] takes: by
/// type (a CPU device only when no other can present), then by the newest Vulkan version, then
/// the first enumerated; a phone has one. With `wanted.instance_pair` (both
/// maintenance instance extensions enabled) and a device that lists
/// `VK_EXT_swapchain_maintenance1` with its feature true, the extension and the feature are
/// enabled on the device; with `wanted.incremental_present` and a device that lists
/// `VK_KHR_incremental_present`, that extension is enabled too, and likewise `wanted.display_timing`
/// with `VK_GOOGLE_display_timing`; otherwise the device is made as
/// it always was.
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
        // SAFETY: `pd` came from this instance, and the instance is valid (caller).
        .filter_map(|pd| unsafe { candidate_for(instance, surface_fn, surface, wanted, pd) })
        .collect();
    let ranked: Vec<_> = candidates.iter().map(|c| (c.kind, c.version)).collect();
    let chosen = choose_device(&ranked).ok_or(RenderError::Unsupported(
        "no vulkan 1.1 device that can present",
    ))?;
    let candidate = candidates.swap_remove(chosen);
    // SAFETY: the candidate's device came from this instance (above).
    unsafe { create_device(instance, candidate) }
}

/// `pd` as a candidate: Vulkan 1.1 or newer, `VK_KHR_swapchain`, and a queue family that draws
/// and presents to `surface`; `None` when it is none of that.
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
    // SAFETY: `pd` is valid (caller).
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
    // SAFETY: valid instance and device (caller); the instance is Vulkan 1.1 or newer
    // (`check_api_version` checked the device, and the instance was made at the loader's
    // version, which is at least 1.1).
    let present_fences =
        unsafe { device_gives_present_fences(instance, pd, wanted.instance_pair, &listed) };
    // SAFETY: `pd` is valid (caller).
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

/// Makes the logical device for `candidate`, with `VK_KHR_swapchain`, with
/// `VK_EXT_swapchain_maintenance1` and its feature when the candidate gives present fences, and
/// with `VK_KHR_incremental_present` when the candidate gives incremental present, and with the
/// `occlusionQueryPrecise` feature when the candidate has it (the frame report is on and the
/// device lists it).
///
/// # Safety
/// `candidate`'s device came from `instance`.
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
    // The one core feature the backend enables: precise occlusion queries, for the report's
    // hidden pixels, only with the report on and where the device lists it. Every other feature
    // stays off, and with the report off the device is made with none.
    let features =
        vk::PhysicalDeviceFeatures::default().occlusion_query_precise(candidate.occlusion_precise);
    let mut info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queues)
        .enabled_features(&features);
    if candidate.present_fences {
        info = info.push_next(&mut maintenance);
    }
    let info = info.enabled_extension_names(&extensions);
    // SAFETY: `info` and its arrays outlive the call; `candidate.physical` is valid.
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

/// A buffer in host-visible memory, persistently mapped: host-coherent, except for a readback
/// buffer ([`HostBuffer::new_for_readback`]), which may be cached and not coherent.
pub(crate) struct HostBuffer {
    pub buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    mapped: NonNull<u8>,
    pub size: u64,
    /// Whether the memory type is `HOST_COHERENT`. When it is not, a host read of what the
    /// device wrote needs [`HostBuffer::invalidate`] first, and zeroing the mapping needs a
    /// flush to reach the memory ([`HostBuffer::destroy`] does it).
    coherent: bool,
}

// SAFETY: the mapping is owned by this buffer and only written through
// `&mut self`; Vulkan memory mappings are not tied to the creating thread.
unsafe impl Send for HostBuffer {}

impl HostBuffer {
    /// A placeholder that owns nothing; destroying it is a no-op.
    pub fn null() -> Self {
        Self {
            buffer: vk::Buffer::null(),
            memory: vk::DeviceMemory::null(),
            mapped: NonNull::dangling(),
            size: 0,
            coherent: true,
        }
    }

    /// A buffer in `HOST_VISIBLE | HOST_COHERENT` memory, for what the CPU writes.
    pub fn new(gpu: &Gpu, size: u64, usage: vk::BufferUsageFlags) -> Result<Self, RenderError> {
        let host = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        Self::create(gpu, size, usage, |bits| {
            gpu.memory_type(bits, host).map(|index| (index, true))
        })
    }

    /// A buffer the host reads after the GPU wrote it: `HOST_VISIBLE | HOST_CACHED` memory
    /// where the device has it, else coherent memory (`pick_readback_memory`). When the type is
    /// not coherent, the caller invalidates before a read ([`HostBuffer::invalidate`]).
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

    /// The buffer and its memory; `pick` chooses the memory type from the buffer's allowed
    /// types and says whether it is coherent.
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
        // SAFETY: on any failure below the objects made so far are destroyed
        // and never used again.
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
                // SAFETY: the buffer was never handed out.
                unsafe { d.destroy_buffer(buffer, None) };
                Err(e)
            }
        }
    }

    /// Copies `bytes` to `offset`. The range must lie inside the buffer (checked).
    ///
    /// # Safety
    /// No submission that is pending or not finished reads `offset..offset + bytes.len()`: the
    /// caller waited on the fence of the last submission that read the range, or for the device
    /// to go idle. A host write that races a device read breaks the Vulkan memory model.
    pub unsafe fn write(&mut self, offset: u64, bytes: &[u8]) {
        let end = offset.checked_add(bytes.len() as u64);
        assert!(
            end.is_some_and(|e| e <= self.size),
            "host buffer write out of bounds"
        );
        // SAFETY: the range is inside the mapping (checked above), which is ours alone while
        // we hold `&mut self`; no submission reads it (this function's contract), and the
        // mapping is coherent; `bytes` cannot overlap device memory.
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                self.mapped.as_ptr().add(offset as usize),
                bytes.len(),
            );
        }
    }

    /// Zeroes the whole mapping. Staging memory holds glyph pixels (which glyphs were drawn
    /// can tell what text was shown), and the ring the instances that place them. Outside
    /// tests only [`HostBuffer::destroy`] calls it. Between uploads a staging buffer is wiped
    /// by range instead ([`HostBuffer::wipe_front`]).
    ///
    /// # Safety
    /// No submission that is pending or not finished reads the buffer (as
    /// [`HostBuffer::write`]).
    unsafe fn wipe(&mut self) {
        // Staging grows to several MiB for a color atlas reupload, so wiping all of it is a
        // one-time pause of a few milliseconds on the render thread when the buffer is
        // replaced or the backend goes. That is accepted: it happens only then.
        // SAFETY: no submission reads any of the buffer (this function's contract).
        unsafe { self.wipe_front(self.size) };
    }

    /// Zeroes the first `len` bytes of the mapping (all of it when `len` is larger): the
    /// bytes a staging upload wrote, which start at offset 0. Allocates nothing.
    ///
    /// # Safety
    /// No submission that is pending or not finished reads the first `len` bytes (as
    /// [`HostBuffer::write`]).
    pub(super) unsafe fn wipe_front(&mut self, len: u64) {
        // SAFETY: the range is inside the mapping (`0..len` cut to `size`) and the rest is this
        // function's contract.
        unsafe { self.wipe_range(0..len.min(self.size)) };
    }

    /// Zeroes `range` of the mapping, allocating nothing; an empty or reversed range wipes
    /// nothing. The bytes of a later part of a ring slice are wiped through this, as the front of
    /// a staging buffer is through [`HostBuffer::wipe_front`].
    ///
    /// # Panics
    /// When the range ends past the mapping (checked before any byte is touched).
    ///
    /// # Safety
    /// No submission that is pending or not finished reads `range` (as [`HostBuffer::write`]).
    pub(super) unsafe fn wipe_range(&mut self, range: Range<u64>) {
        assert!(range.end <= self.size, "host buffer wipe out of bounds");
        // A reversed range is empty at its end, which the check above holds inside the mapping.
        let start = range.start.min(range.end);
        let len = (range.end - start) as usize;
        // SAFETY: `start..end` is inside the mapping (checked above), which is ours alone while
        // we hold `&mut self`, and no submission reads those bytes (this function's contract); a
        // null buffer's mapping is empty, and a dangling pointer is valid for 0 bytes.
        let mapping = unsafe {
            std::slice::from_raw_parts_mut(self.mapped.as_ptr().add(start as usize), len)
        };
        // `zeroize` (inside `wipe`) writes each byte with a volatile write, so the compiler
        // cannot drop them.
        crate::backend::wipe(mapping);
    }

    /// Makes what the device wrote to the buffer visible to host reads, when its memory is not
    /// coherent; nothing for a coherent buffer.
    ///
    /// # Safety
    /// `d` is the buffer's device, and the fence of the last submission that wrote the buffer
    /// was waited on.
    #[cfg(any(test, feature = "lab"))]
    pub(super) unsafe fn invalidate(&self, d: &ash::Device) -> Result<(), vk::Result> {
        if self.coherent || self.size == 0 {
            return Ok(());
        }
        // The range starts at 0 and covers the whole allocation, which the specification allows
        // for any `nonCoherentAtomSize`.
        let range = vk::MappedMemoryRange::default()
            .memory(self.memory)
            .offset(0)
            .size(vk::WHOLE_SIZE);
        // SAFETY: the memory belongs to `d` and is mapped (a live buffer), and the writes it
        // makes visible are finished (caller).
        unsafe { d.invalidate_mapped_memory_ranges(&[range]) }
    }

    /// The whole mapping, to read what the GPU wrote into it.
    ///
    /// # Safety
    /// No submission that writes the buffer is pending or not finished: the caller waited on
    /// the fence of the last submission that wrote it, and the writes were made available to the
    /// host (the submission ended with a `HOST_READ` barrier, and the buffer is host-coherent or
    /// [`HostBuffer::invalidate`] ran after the wait). A host read that races a device write
    /// breaks the Vulkan memory model.
    #[cfg(any(test, feature = "lab"))]
    pub(super) unsafe fn read(&self) -> &[u8] {
        // SAFETY: the mapping covers `size` bytes and nothing on the host writes it while we
        // hold `&self` (writes take `&mut self`); the device does not write it (this
        // function's contract).
        unsafe { std::slice::from_raw_parts(self.mapped.as_ptr(), self.size as usize) }
    }

    /// The whole mapping, for tests to read what a buffer holds.
    #[cfg(test)]
    pub(super) fn bytes(&self) -> &[u8] {
        // SAFETY: a test's buffer is plain memory (`over`) that no submission writes.
        unsafe { self.read() }
    }

    /// A buffer over `memory`, which stands in for a mapping (tests: no device). Never
    /// destroyed: its handles are null. The buffer keeps `memory`'s pointer but not its
    /// borrow.
    ///
    /// # Safety
    /// `memory` outlives the returned buffer, and nothing reads or writes it except through the
    /// buffer while the buffer lives.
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

    /// # Safety
    /// The GPU must be done with the buffer.
    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        // Wiped before the memory goes back to the driver, which may hand it to anyone.
        // SAFETY: the GPU is done with the buffer (this function's contract), so no
        // submission reads it.
        unsafe { self.wipe() };
        if !self.coherent && self.size > 0 {
            let range = vk::MappedMemoryRange::default()
                .memory(self.memory)
                .offset(0)
                .size(vk::WHOLE_SIZE);
            // Cached memory that is not coherent keeps the host's zeros in the CPU cache until
            // they are flushed; without it the memory could still hold what the device wrote,
            // and a late write-back of dirty cache lines could land on the memory's next owner.
            // SAFETY: the memory belongs to `device`, is mapped, and was just written.
            let flushed = unsafe { device.flush_mapped_memory_ranges(&[range]) };
            // `destroy` cannot report a failed flush and the memory goes back either way, so it
            // stays infallible; a debug build shows the failure.
            debug_assert!(flushed.is_ok(), "flushing the wiped readback buffer failed");
        }
        // Nothing is mapped any more: a later wipe or destroy touches no memory.
        self.mapped = NonNull::dangling();
        self.size = 0;
        // SAFETY: guaranteed by the caller. Freeing the memory unmaps it;
        // null handles (see `null`) are ignored by Vulkan.
        unsafe {
            device.destroy_buffer(self.buffer, None);
            device.free_memory(self.memory, None);
        }
    }
}

#[cfg(test)]
mod tests;
