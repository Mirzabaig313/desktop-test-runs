//! The frame-statistics system property and the `vulkan=` log line.

/// `adb shell setprop debug.framebind.frame_stats 1` turns the once-a-second `frames=` log line on
/// in a release build. Read once, when the host is created.
#[cfg_attr(
    not(target_os = "android"),
    expect(dead_code, reason = "read only by the Android-only `nativeCreate`")
)]
pub const FRAME_STATS_PROPERTY: &std::ffi::CStr = c"debug.framebind.frame_stats";

/// The device facts of the `vulkan=` line.
#[cfg(any(test, target_os = "android"))]
pub struct GpuFacts<'a> {
    pub name: &'a str,
    /// The raw version. Its encoding is the vendor's own, so it prints in hex.
    pub driver: u32,
    /// Whether the opaque path keeps paint order by depth.
    pub depth: bool,
    /// Whether the device was made with `occlusionQueryPrecise`.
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
