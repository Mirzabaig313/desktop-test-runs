//! What Windows' connectivity hint and an interface's type mean for the plugin.

use std::ffi::CStr;

use framebind_plugin_connectivity::{Connectivity, NetworkKind};

/// `NL_NETWORK_CONNECTIVITY_HINT` (`nldef.h`). The three flags are `BOOLEAN`, a byte whose every
/// value but 0 is true. A Rust `bool` holds 0 and 1 only, so they are bytes here.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct ConnectivityHint {
    /// `NL_NETWORK_CONNECTIVITY_LEVEL_HINT`.
    pub(crate) level: i32,
    /// `NL_NETWORK_CONNECTIVITY_COST_HINT`.
    pub(crate) cost: i32,
    pub(crate) approaching_data_limit: u8,
    pub(crate) over_data_limit: u8,
    pub(crate) roaming: u8,
}

/// `NetworkConnectivityLevelHint*` (`nldef.h`). `Unknown` is 0.
pub(crate) const LEVEL_NONE: i32 = 1;
pub(crate) const LEVEL_LOCAL_ACCESS: i32 = 2;
pub(crate) const LEVEL_INTERNET_ACCESS: i32 = 3;
/// A captive portal.
pub(crate) const LEVEL_CONSTRAINED_INTERNET_ACCESS: i32 = 4;
/// A network that apps do not get by default.
pub(crate) const LEVEL_HIDDEN: i32 = 5;

/// `NetworkConnectivityCostHint*` (`nldef.h`). `Unknown` is 0 and `Unrestricted` 1.
pub(crate) const COST_FIXED: i32 = 2;
pub(crate) const COST_VARIABLE: i32 = 3;

/// `IF_TYPE_*` (`ipifcons.h`).
pub(crate) const TYPE_ETHERNET: u32 = 6;
pub(crate) const TYPE_IEEE80211: u32 = 71;
/// Mobile broadband, of the GSM family and of the CDMA family.
pub(crate) const TYPE_WWANPP: u32 = 243;
pub(crate) const TYPE_WWANPP2: u32 = 244;

/// The state of `hint`, or `None` when its level is unknown. `interface_type` gives the type of the
/// default route's interface and is called only when there is a network.
pub(crate) fn connectivity_of(
    hint: ConnectivityHint,
    interface_type: impl FnOnce() -> Option<u32>,
) -> Option<Connectivity> {
    let is_online = match hint.level {
        LEVEL_INTERNET_ACCESS => true,
        LEVEL_CONSTRAINED_INTERNET_ACCESS => false,
        LEVEL_NONE | LEVEL_LOCAL_ACCESS | LEVEL_HIDDEN => {
            return Some(Connectivity::new(false, false, NetworkKind::None));
        }
        _ => return None,
    };
    let is_metered = matches!(hint.cost, COST_FIXED | COST_VARIABLE)
        || [
            hint.approaching_data_limit,
            hint.over_data_limit,
            hint.roaming,
        ]
        .iter()
        .any(|flag| *flag != 0);
    let kind = interface_type().map_or(NetworkKind::Other, kind_of);
    Some(Connectivity::new(is_online, is_metered, kind))
}

fn kind_of(interface_type: u32) -> NetworkKind {
    match interface_type {
        TYPE_IEEE80211 => NetworkKind::Wifi,
        TYPE_ETHERNET => NetworkKind::Wired,
        TYPE_WWANPP | TYPE_WWANPP2 => NetworkKind::Cellular,
        _ => NetworkKind::Other,
    }
}

/// The functions of `iphlpapi.dll` that are looked up at run time. The first two need Windows 10
/// version 2004.
const FUNCTION_NAMES: [&CStr; 3] = [
    c"GetNetworkConnectivityHint",
    c"NotifyNetworkConnectivityHintChange",
    c"CancelMibChangeNotify2",
];

/// Gives the read, the registration and its cancel, in this order. `None` when one is missing, so
/// the half never registers what it cannot cancel.
pub(crate) fn find_functions<T>(find: impl Fn(&CStr) -> Option<T>) -> Option<[T; 3]> {
    let [read, register, cancel] = FUNCTION_NAMES.map(find);
    Some([read?, register?, cancel?])
}
