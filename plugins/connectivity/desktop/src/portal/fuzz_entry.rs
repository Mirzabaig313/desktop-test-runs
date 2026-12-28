//! The entry for the `network_status` fuzz target in `fuzz/`: the readers of what the portal answers
//! about the network. The module exists only when cargo-fuzz builds with `--cfg fuzzing`, so the
//! stable build never sees it.

use framebind_plugin_connectivity::{Connectivity, NetworkKind};
use framebind_portal::fuzz_entry::{Input, METHOD_RETURN};
use zbus::OwnedStructure;

use super::{read_flag, read_number, read_status};

/// Reads `bytes` as the answer to `GetStatus` and to each of the three older questions, in the form
/// that the first byte chooses. `fuzz/seed-bus-messages.sh` writes the seeds.
///
/// A flag or a number that is read is the first four bytes of its body. A state that is read is one
/// that the plugin has.
pub fn network_status(bytes: &[u8]) {
    let signatures = ["a{sv}", "b", "u", "a{ss}", "v", "bbu"];
    let Some(input) = Input::new(bytes, &signatures) else {
        return;
    };
    let Some(message) = input.message(METHOD_RETURN, &[]) else {
        return;
    };
    // As `Proxy::call_with_flags` reads an answer.
    let Ok(reply) = message.body().deserialize::<OwnedStructure>() else {
        return;
    };
    if let Some(flag) = read_flag(&reply) {
        assert_eq!(input.shape, 1);
        assert_eq!(input.number_at(0), Some(flag.into()));
    }
    if let Some(number) = read_number(&reply) {
        assert_eq!(input.shape, 2);
        assert_eq!(input.number_at(0), Some(number));
    }
    if let Some(state) = read_status(&reply) {
        assert_eq!(input.shape, 0);
        let none = Connectivity::new(false, false, NetworkKind::None);
        assert!(state == none || state.kind == NetworkKind::Other);
    }
}
