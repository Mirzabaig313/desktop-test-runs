//! What the portal's three values mean.

use framebind_plugin_connectivity::{Connectivity, NetworkKind};

use crate::portal_rules::connectivity_of;

const NO_NETWORK: Connectivity = Connectivity::new(false, false, NetworkKind::None);

#[test]
fn only_the_full_network_is_online() {
    for (connectivity, is_online) in [(1, false), (2, false), (3, false), (4, true)] {
        for metered in [false, true] {
            assert_eq!(
                connectivity_of(true, metered, connectivity),
                Some(Connectivity::new(is_online, metered, NetworkKind::Other)),
                "connectivity {connectivity}"
            );
        }
    }
}

#[test]
fn no_route_is_no_network() {
    for connectivity in 1..=3 {
        for metered in [false, true] {
            let state = connectivity_of(false, metered, connectivity);
            assert_eq!(state, Some(NO_NETWORK), "connectivity {connectivity}");
        }
    }
}

#[test]
fn a_contradiction_is_not_known() {
    assert_eq!(connectivity_of(false, false, 4), None);
}

#[test]
fn a_connectivity_out_of_range_is_not_known() {
    for connectivity in [0, 5, u32::MAX] {
        for available in [false, true] {
            let state = connectivity_of(available, false, connectivity);
            assert_eq!(state, None, "connectivity {connectivity}");
        }
    }
}
