//! The lines an ended lab still owes the log. A lab ends when one of its frames fails (the
//! backend destroys it, or strands it for its own drop), and a line that was due and not yet
//! taken (a failing verdict of the readback check, a replay line) lived in the lab. The failure
//! that ends the lab must not take the numbers with it, so the backend drains them into a
//! [`KeptLines`] of its own before the lab goes, and `take_identity_line` and `take_replay_line`
//! read it after the lab is gone. Both kinds of line use this one slot (a line each).

use super::Lab;
use super::readback::{IdentityState, Verdicts, lines_of};
use super::replay::ReplayState;

/// The replay line and the readback verdicts that were due when the lab ended.
#[derive(Default)]
pub(in crate::vulkan) struct KeptLines {
    replay: Option<String>,
    identity: Verdicts,
}

impl KeptLines {
    /// Takes what the ending lab has due: its replay line and, when the check is on, its
    /// verdict. The lab keeps nothing of them.
    pub(super) fn keep_from(
        &mut self,
        replay: &mut ReplayState,
        identity: Option<&mut IdentityState>,
    ) {
        if let Some(line) = replay.take_line() {
            self.replay = Some(line);
        }
        let Some(state) = identity else {
            return;
        };
        for (kept, due) in self.identity.iter_mut().zip(state.take_verdicts()) {
            if due.is_some() {
                *kept = due;
            }
        }
    }

    /// The replay line that is due, once: the live `lab`'s first, else the kept one.
    pub(in crate::vulkan) fn take_replay_line(&mut self, lab: Option<&mut Lab>) -> Option<String> {
        lab.and_then(Lab::take_line).or_else(|| self.replay.take())
    }

    /// The readback line that is due, once: the live `lab`'s first, else the kept one.
    pub(in crate::vulkan) fn take_identity_line(
        &mut self,
        lab: Option<&mut Lab>,
    ) -> Option<String> {
        lab.and_then(Lab::take_identity_line)
            .or_else(|| lines_of(&std::mem::take(&mut self.identity)))
    }
}

#[cfg(test)]
mod tests;
