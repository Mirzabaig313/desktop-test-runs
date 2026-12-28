//! Where a half's notifications go.

use super::MAX_NOTIFY_CALL_MS;
use super::names::{program_name, stacks_posts};
use super::slots::{ConnectionLife, REMOVAL_HOLD_MS};
use crate::clock::Clock;
use crate::connection::Bus;

/// The desktop that a half's notifications are posted on, or a test's stand-in for it.
pub struct Desktop {
    /// The bus the portal is on.
    pub bus: Bus,
    /// The program's file name, read before an update can replace the file.
    pub program: String,
    /// Whether the portal puts a post beside the one it replaces, as Plasma's does.
    pub stacks_posts: bool,
    /// How long a call waits, in milliseconds: [`MAX_NOTIFY_CALL_MS`] except in tests.
    pub bound_ms: u32,
    /// How old a post is before its removal is sent, in milliseconds: 500 except in tests.
    pub hold_ms: u32,
    /// An app id for a test, in place of the process's.
    pub test_id: Option<&'static str>,
    /// How long the connection lives.
    pub connection_life: ConnectionLife,
    /// What the limits, the age of a post and the second removal go by.
    pub clock: Clock,
}

impl Desktop {
    pub(super) fn here() -> Desktop {
        Desktop {
            stacks_posts: stacks_posts(),
            ..Desktop::on(Bus::Session, program_name())
        }
    }

    /// A desktop whose portal is on `bus` and replaces posts, with the usual limits.
    pub(super) fn on(bus: Bus, program: String) -> Desktop {
        Desktop {
            bus,
            program,
            stacks_posts: false,
            bound_ms: MAX_NOTIFY_CALL_MS,
            hold_ms: REMOVAL_HOLD_MS,
            test_id: None,
            connection_life: ConnectionLife::WhileShown,
            clock: Clock::default(),
        }
    }
}
