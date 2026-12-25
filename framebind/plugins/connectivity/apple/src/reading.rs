//! What the half reads of one network path, and the state it means: plain values and one pure
//! function, so every host tests the mapping.

use framebind_plugin_connectivity::{Connectivity, NetworkKind};

/// `nw_path_status_satisfied`: a usable route (`Network/path.h:53-54`).
pub(crate) const SATISFIED: u32 = 1;
/// `nw_path_status_unsatisfied`: no usable route (`Network/path.h:55-56`).
pub(crate) const UNSATISFIED: u32 = 2;
/// `nw_path_status_satisfiable`: no usable route until a connection attempt brings one up
/// (`Network/path.h:57-58`).
pub(crate) const SATISFIABLE: u32 = 3;

/// The values read from one path, as the platform gave them.
#[derive(Clone, Copy, Default)]
pub(crate) struct PathReading {
    /// `nw_path_status_t`; 0 is `nw_path_status_invalid` (`Network/path.h:50-59`).
    pub(crate) status: u32,
    pub(crate) is_expensive: bool,
    /// Low Data Mode.
    pub(crate) is_constrained: bool,
    pub(crate) uses_wifi: bool,
    pub(crate) uses_cellular: bool,
    pub(crate) uses_wired: bool,
}

/// The state `path` means, or `None` when it tells nothing: an invalid path, or a status this
/// crate does not know.
///
/// With no usable route there is no default network, so nothing is metered and the kind is
/// `None`, as the Kotlin half's `ConnectivityModel.NO_NETWORK`. The order of the kinds is its
/// `summary`'s.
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

/// The first of Wi-Fi, cellular and wired that `path` uses, else another kind: a VPN's interface
/// alone, say, whose type is `nw_interface_type_other` (`Network/interface.h:61-65`).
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
