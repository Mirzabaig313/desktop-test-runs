//! The values the half reads of one network path, and the state they mean.

use framebind_plugin_connectivity::{Connectivity, NetworkKind};

/// `nw_path_status_satisfied`: a usable route (`Network/path.h`).
pub(crate) const SATISFIED: u32 = 1;
/// `nw_path_status_unsatisfied`: no usable route.
pub(crate) const UNSATISFIED: u32 = 2;
/// `nw_path_status_satisfiable`: no usable route until a connection attempt brings one up.
pub(crate) const SATISFIABLE: u32 = 3;

#[derive(Clone, Copy, Default)]
pub(crate) struct PathReading {
    /// `nw_path_status_t`. 0 is `nw_path_status_invalid`.
    pub(crate) status: u32,
    pub(crate) is_expensive: bool,
    /// Low Data Mode.
    pub(crate) is_constrained: bool,
    pub(crate) uses_wifi: bool,
    pub(crate) uses_cellular: bool,
    pub(crate) uses_wired: bool,
}

/// The state `path` means, or `None` for an invalid path and a status this crate does not know.
///
/// With no usable route nothing is metered and the kind is `None`, as in the Kotlin half.
pub(crate) fn connectivity_of(path: PathReading) -> Option<Connectivity> {
    match path.status {
        SATISFIED => Some(Connectivity::new(
            true,
            path.is_expensive || path.is_constrained,
            kind_of(path),
        )),
        UNSATISFIED | SATISFIABLE => Some(Connectivity::new(false, false, NetworkKind::None)),
        _ => None,
    }
}

/// The first of Wi-Fi, cellular and wired that `path` uses. `Other` is, for example, a VPN's
/// interface alone (`nw_interface_type_other`).
fn kind_of(path: PathReading) -> NetworkKind {
    if path.uses_wifi {
        NetworkKind::Wifi
    } else if path.uses_cellular {
        NetworkKind::Cellular
    } else if path.uses_wired {
        NetworkKind::Wired
    } else {
        NetworkKind::Other
    }
}
