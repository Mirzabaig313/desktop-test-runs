//! For the halves' tests: notifications on a test's own bus, and a lost connection. Not for use
//! outside tests, as a shorter wait can lose a removal.

use std::any::Any;

use super::Notices;
use crate::connection::Bus;

pub use super::desktop::Desktop;
pub use crate::clock::Clock;

/// A desktop whose portal is on `bus` and replaces posts, with the usual limits.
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

/// Closes the connection under `notices`. False when it has none.
pub async fn lose_connection<const SLOTS: usize>(notices: &Notices<SLOTS>) -> bool {
    match notices.link.held_connection() {
        Some(connection) => zbus::Connection::clone(&connection).close().await.is_ok(),
        None => false,
    }
}
