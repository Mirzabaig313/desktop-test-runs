//! The frame-statistics system property and the `vulkan=` log line.

/// The system property that turns the host's once-a-second `frames=` log line on in a release
/// build (`adb shell setprop debug.framebind.frame_stats 1`, which `scripts/measure.sh` and
/// `scripts/compare.sh` set before they start the app). The host reads it once, when it is
/// created. Any `debug.` property may be set from `adb shell`; no permission is involved.
#[cfg_attr(
    not(target_os = "android"),
    expect(dead_code, reason = "read only by the Android-only `nativeCreate`")
)]
pub const FRAME_STATS_PROPERTY: &std::ffi::CStr = c"debug.framebind.frame_stats";

/// The device facts of the `vulkan=` line, given only while the frames line is logged. Device
/// facts, never user data; the vendor id is not logged.
#[cfg(any(test, target_os = "android"))]
pub struct GpuFacts<'a> {
    /// The device's name, as `VulkanBackend::device_name` makes it safe for the line.
    pub name: &'a str,
    /// The driver's raw version number; its encoding is the vendor's own, so it prints in hex.
    pub driver: u32,
    /// Whether the opaque path keeps paint order by depth.
    pub depth: bool,
    /// Whether the device was made with `occlusionQueryPrecise` (the frame report is on and the
    /// device lists it).
    pub occlusion_precise: bool,
}

/// The `vulkan=` log line: the version, and with `gpu`
/// ` gpu=<name> driver=0x<hex> depth=<1|0> occlusion_precise=<1|0>`.
#[cfg(any(test, target_os = "android"))]
pub fn vulkan_log_line((major, minor): (u32, u32), gpu: Option<GpuFacts<'_>>) -> String {
    match gpu {
        Some(facts) => format!(
            "vulkan={major}.{minor} gpu={} driver={:#x} depth={} occlusion_precise={}",
            facts.name,
            facts.driver,
            u8::from(facts.depth),
            u8::from(facts.occlusion_precise)
        ),
        None => format!("vulkan={major}.{minor}"),
    }
}

#[cfg(test)]
mod tests;
