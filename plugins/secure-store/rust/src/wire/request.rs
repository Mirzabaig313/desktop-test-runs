//! The requests, as the app's side writes them. The callers have checked the name and the secret.

use framebind_core::plugin::Writer;

use super::{Switches, start_message};

pub(crate) fn put(switches: Switches, name: &str, secret: &[u8]) -> Writer {
    let mut request = start_message();
    request.u8(switches.0).str(name).bytes(secret);
    request
}

pub(crate) fn get(switches: Switches, name: &str) -> Writer {
    let mut request = start_message();
    request.u8(switches.0).str(name);
    request
}

pub(crate) fn delete(name: &str) -> Writer {
    let mut request = start_message();
    request.str(name);
    request
}

pub(crate) fn clear() -> Writer {
    start_message()
}

pub(crate) fn security(switches: Switches) -> Writer {
    let mut request = start_message();
    request.u8(switches.0);
    request
}

pub(crate) fn unlock(switches: Switches) -> Writer {
    let mut request = start_message();
    request.u8(switches.0);
    request
}
