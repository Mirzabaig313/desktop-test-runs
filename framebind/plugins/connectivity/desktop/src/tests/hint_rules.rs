//! What a connectivity hint and an interface's type mean, and the lookup's all or nothing.

use std::cell::Cell;

use framebind_plugin_connectivity::{Connectivity, NetworkKind};

use crate::hint_rules::{ConnectivityHint, connectivity_of, find_functions};

const UNRESTRICTED: ConnectivityHint = ConnectivityHint {
    level: 3,
    cost: 1,
    approaching_data_limit: 0,
    over_data_limit: 0,
    roaming: 0,
};

/// The state of `hint` on an Ethernet interface.
fn wired(hint: ConnectivityHint) -> Option<Connectivity> {
    connectivity_of(hint, || Some(6))
}

#[test]
fn every_level_has_its_state() {
    let no_network = Connectivity::new(false, false, NetworkKind::None);
    let expected = [
        (0, None),
        (1, Some(no_network)),
        (2, Some(no_network)),
        (3, Some(Connectivity::new(true, true, NetworkKind::Wired))),
        (4, Some(Connectivity::new(false, true, NetworkKind::Wired))),
        (5, Some(no_network)),
        (6, None),
        (-1, None),
        (i32::MAX, None),
    ];
    for (level, state) in expected {
        // Metered, so a state with no network shows that it drops the cost.
        let hint = ConnectivityHint {
            level,
            cost: 2,
            ..UNRESTRICTED
        };
        assert_eq!(wired(hint), state, "level {level}");
    }
}

#[test]
fn a_cost_or_a_flag_is_metered() {
    let is_metered = |hint| wired(hint).expect("the level is known").metered;
    for (cost, metered) in [(0, false), (1, false), (2, true), (3, true), (4, false)] {
        let hint = ConnectivityHint {
            cost,
            ..UNRESTRICTED
        };
        assert_eq!(is_metered(hint), metered, "cost {cost}");
    }
    // Every byte but 0 is a true `BOOLEAN`.
    for flag in [1, 2, u8::MAX] {
        assert!(is_metered(ConnectivityHint {
            approaching_data_limit: flag,
            ..UNRESTRICTED
        }));
        assert!(is_metered(ConnectivityHint {
            over_data_limit: flag,
            ..UNRESTRICTED
        }));
        assert!(is_metered(ConnectivityHint {
            roaming: flag,
            ..UNRESTRICTED
        }));
    }
}

#[test]
fn every_interface_type_has_its_kind() {
    let kinds = [
        (Some(71), NetworkKind::Wifi),
        (Some(6), NetworkKind::Wired),
        (Some(243), NetworkKind::Cellular),
        (Some(244), NetworkKind::Cellular),
        // A VPN's: PPP, a virtual interface, a tunnel.
        (Some(23), NetworkKind::Other),
        (Some(53), NetworkKind::Other),
        (Some(131), NetworkKind::Other),
        (Some(u32::MAX), NetworkKind::Other),
        (None, NetworkKind::Other),
    ];
    for (interface_type, kind) in kinds {
        let state = connectivity_of(UNRESTRICTED, || interface_type);
        let state = state.expect("the level is known");
        assert_eq!(state.kind, kind, "type {interface_type:?}");
        assert!(state.online);
    }
}

#[test]
fn no_network_asks_for_no_interface() {
    for level in [0, 1, 2, 5] {
        let is_asked = Cell::new(false);
        let hint = ConnectivityHint {
            level,
            ..UNRESTRICTED
        };
        connectivity_of(hint, || {
            is_asked.set(true);
            None
        });
        assert!(!is_asked.get(), "level {level}");
    }
}

#[test]
fn a_lookup_lacking_a_function_finds_none() {
    let all = find_functions(|name| Some(name.to_owned())).expect("each name is found");
    assert_eq!(
        all.each_ref().map(|name| name.to_str().expect("ASCII")),
        [
            "GetNetworkConnectivityHint",
            "NotifyNetworkConnectivityHintChange",
            "CancelMibChangeNotify2",
        ]
    );
    for missing in &all {
        let found = find_functions(|name| (name != missing.as_c_str()).then_some(()));
        assert_eq!(found, None, "without {missing:?}");
    }
    // Windows 10 before version 2004.
    let found = find_functions(|name| (name == c"CancelMibChangeNotify2").then_some(()));
    assert_eq!(found, None);
}
