//! The codes of `PermissionState`, compared with `plugins/permission-states.txt`. The Kotlin test
//! `PermissionStatesTest` reads the same file.

use std::collections::BTreeMap;

use super::*;

const SHARED_LIST: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../plugins/permission-states.txt"
));

/// A state that is missing here makes `an_unknown_state_byte_is_bad_message` fail.
const STATES: [PermissionState; 4] = [
    PermissionState::Granted,
    PermissionState::Denied,
    PermissionState::Blocked,
    PermissionState::NotDeclared,
];

/// The state's name in the shared list.
fn list_name(state: PermissionState) -> &'static str {
    match state {
        PermissionState::Granted => "GRANTED",
        PermissionState::Denied => "DENIED",
        PermissionState::Blocked => "BLOCKED",
        PermissionState::NotDeclared => "NOT_DECLARED",
    }
}

/// Fails on a line that is not `NAME = <byte>` and on a repeated name or code.
fn shared_list() -> BTreeMap<&'static str, u8> {
    let mut codes = BTreeMap::new();
    for line in SHARED_LIST.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, code) = line
            .split_once(" = ")
            .unwrap_or_else(|| panic!("{line:?} is not `NAME = code`"));
        let code: u8 = code
            .parse()
            .unwrap_or_else(|_| panic!("{line:?}'s code is not a byte"));
        assert!(
            !codes.values().any(|&c| c == code),
            "code {code} is listed twice"
        );
        assert!(codes.insert(name, code).is_none(), "{name} is listed twice");
    }
    codes
}

#[test]
fn permission_codes_match_the_shared_list() {
    let listed = shared_list();
    let ours: BTreeMap<&'static str, u8> = STATES
        .iter()
        .map(|&state| (list_name(state), state.to_wire()))
        .collect();
    assert_eq!(ours, listed, "the Rust codes differ from the shared list");
    for state in STATES {
        assert_eq!(
            PermissionState::from_wire(state.to_wire()),
            Ok(state),
            "{} does not read back",
            list_name(state)
        );
    }
    assert!(
        !listed.values().any(|&code| code == 0),
        "0 must stay no state"
    );
}

#[test]
fn an_unknown_state_byte_is_bad_message() {
    let listed: Vec<u8> = STATES.iter().map(|state| state.to_wire()).collect();
    let unknown: Vec<u8> = (0..=u8::MAX).filter(|b| !listed.contains(b)).collect();
    assert_eq!(unknown.len(), 256 - STATES.len());
    for byte in unknown {
        assert_eq!(
            PermissionState::from_wire(byte),
            Err(PluginError::BadMessage),
            "byte {byte} decoded to a state"
        );
    }
}
