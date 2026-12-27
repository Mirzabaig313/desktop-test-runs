//! For the tests of the halves: notifications on a bus of the test's, and a lost connection. No half
//! uses it outside its tests: a shorter wait here can lose a removal.

use std::any::Any;

use super::Notices;
use crate::connection::Bus;

pub use super::desktop::Desktop;

/// A desktop whose portal is on `bus` and replaces a post, with the limits of the real one.
pub fn desktop(bus: Bus, program: &str) -> Desktop {
    Desktop::on(bus, program.to_owned())
}

/// [`Notices::new`] on `desktop`.
pub fn notices<const SLOTS: usize>(
    desktop: Desktop,
    prefix: &'static str,
    drop_payload: fn(Box<dyn Any + Send>),
) -> Notices<SLOTS> {
    Notices::on(desktop, prefix, drop_payload)
}

/// Closes the connection of `notices` under what uses it: false when it has none.
pub async fn lose_connection<const SLOTS: usize>(notices: &Notices<SLOTS>) -> bool {
    match notices.link.held_connection() {
        Some(connection) => zbus::Connection::clone(&connection).close().await.is_ok(),
        None => false,
    }
}
