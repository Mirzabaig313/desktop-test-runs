//! What the desktop portal's three values mean for the plugin. They come from another process: a
//! value out of its range, or two that contradict each other, is "not known" (`None`), never
//! offline.

use framebind_plugin_connectivity::{Connectivity, NetworkKind};

/// "Local only", the lowest result of the portal's `GetConnectivity`.
const LOCAL_ONLY: u32 = 1;
/// "Full network", the highest.
const FULL_NETWORK: u32 = 4;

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
