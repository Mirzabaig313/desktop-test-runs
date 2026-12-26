//! What the desktop portal's three values mean for the plugin. They come from another process, so
//! a value outside its range, or two that contradict each other, is "not known" (`None`), never
//! offline.

use framebind_plugin_connectivity::{Connectivity, NetworkKind};

/// "Local only", the lowest connectivity (`org.freedesktop.portal.NetworkMonitor`,
/// `GetConnectivity`).
const LOCAL_ONLY: u32 = 1;
/// "Full network": the host can reach the full internet; the highest connectivity.
const FULL_NETWORK: u32 = 4;

/// The state of the portal's `available`, `metered` and `connectivity`; `None` when they give
/// none.
pub(crate) fn connectivity_of(
    available: bool,
    metered: bool,
    connectivity: u32,
) -> Option<Connectivity> {
    if !(LOCAL_ONLY..=FULL_NETWORK).contains(&connectivity) {
        return None;
    }
    let is_online = connectivity == FULL_NETWORK;
    match (available, is_online) {
        // The full internet with no default route.
        (false, true) => None,
        (false, false) => Some(Connectivity::new(false, false, NetworkKind::None)),
        // The portal names no kind.
        (true, _) => Some(Connectivity::new(is_online, metered, NetworkKind::Other)),
    }
}
