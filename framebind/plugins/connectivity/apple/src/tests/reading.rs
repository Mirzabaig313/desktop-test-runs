//! The mapping of a path's values to the plugin's three.

use framebind_plugin_connectivity::{Connectivity, NetworkKind};

use crate::reading::{PathReading, SATISFIABLE, SATISFIED, UNSATISFIED, connectivity_of};

const OFFLINE: Connectivity = Connectivity::new(false, false, NetworkKind::None);

/// A usable path that uses, in turn, Wi-Fi, a cellular network and a wired one.
fn online(wifi: bool, cellular: bool, wired: bool) -> PathReading {
    PathReading {
        status: SATISFIED,
        uses_wifi: wifi,
        uses_cellular: cellular,
        uses_wired: wired,
        ..PathReading::default()
    }
}

#[test]
fn a_usable_path_is_online() {
    let wifi = connectivity_of(online(true, false, false));
    assert_eq!(
        wifi,
        Some(Connectivity::new(true, false, NetworkKind::Wifi))
    );
}

#[test]
fn an_unusable_path_is_offline() {
    // The other values say nothing with no route: an app gets one offline state.
    for status in [UNSATISFIED, SATISFIABLE] {
        for set in [false, true] {
            let path = PathReading {
                status,
                is_expensive: set,
                is_constrained: set,
                uses_wifi: set,
                uses_cellular: set,
                uses_wired: set,
            };
            assert_eq!(connectivity_of(path), Some(OFFLINE), "{status} {set}");
        }
    }
}

#[test]
fn an_unknown_status_is_not_known() {
    for status in [0, 4, u32::MAX] {
        let path = PathReading {
            status,
            ..online(true, false, false)
        };
        assert_eq!(connectivity_of(path), None, "{status}");
    }
}

#[test]
fn expensive_or_constrained_is_metered() {
    for (is_expensive, is_constrained) in
        [(false, false), (true, false), (false, true), (true, true)]
    {
        let path = PathReading {
            is_expensive,
            is_constrained,
            ..online(true, false, false)
        };
        let metered = is_expensive || is_constrained;
        assert_eq!(
            connectivity_of(path),
            Some(Connectivity::new(true, metered, NetworkKind::Wifi)),
            "expensive {is_expensive}, constrained {is_constrained}"
        );
    }
}

#[test]
fn the_kind_is_the_first_interface_used() {
    // As the Kotlin half's `summary`: Wi-Fi, then cellular, then wired. A path with none of them
    // (a VPN's interface alone, or the loopback) is another kind.
    let cases = [
        ((true, true, true), NetworkKind::Wifi),
        ((true, false, true), NetworkKind::Wifi),
        ((false, true, true), NetworkKind::Cellular),
        ((false, true, false), NetworkKind::Cellular),
        ((false, false, true), NetworkKind::Wired),
        ((false, false, false), NetworkKind::Other),
    ];
    for ((wifi, cellular, wired), kind) in cases {
        assert_eq!(
            connectivity_of(online(wifi, cellular, wired)),
            Some(Connectivity::new(true, false, kind)),
            "wifi {wifi}, cellular {cellular}, wired {wired}"
        );
    }
}
