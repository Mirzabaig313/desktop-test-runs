//! Where a half's notifications go, and how long its calls wait there.

use super::MAX_NOTIFY_CALL_MS;
use super::names::{program_name, stacks_posts};
use super::slots::{ConnectionLife, REMOVAL_HOLD_MS};
use crate::connection::Bus;

/// What a half's notifications are posted on: this desktop, or a test's.
pub struct Desktop {
    /// Where the portal is.
    pub bus: Bus,
    /// The program's file name, read before an update can replace the file.
    pub program: String,
    /// The desktop's portal puts a post beside the one it replaces, as Plasma's does.
    pub stacks_posts: bool,
    /// How long a call waits: [`MAX_NOTIFY_CALL_MS`], or a test's own.
    pub bound_ms: u32,
    /// The age a post has before its removal is sent: 500 ms, or a test's own.
    pub hold_ms: u32,
    /// A test's own app id, in the place of the process's.
    pub test_id: Option<&'static str>,
    /// How long the connection lives.
    pub connection_life: ConnectionLife,
}

impl Desktop {
    /// The desktop the app runs on.
    pub(super) fn here() -> Desktop {
        Desktop {
            stacks_posts: stacks_posts(),
            ..Desktop::on(Bus::Session, program_name())
        }
    }

    /// One whose portal is on `bus` and replaces a post, with the limits of every desktop.
    pub(super) fn on(bus: Bus, program: String) -> Desktop {
        Desktop {
            bus,
            program,
            stacks_posts: false,
            bound_ms: MAX_NOTIFY_CALL_MS,
            hold_ms: REMOVAL_HOLD_MS,
            test_id: None,
            connection_life: ConnectionLife::WhileShown,
        }
    }
}
