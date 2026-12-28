//! The lines that were due when the lab ended. The failure that ends the lab must not lose them.

use super::Lab;
use super::readback::{IdentityState, Verdicts, lines_of};
use super::replay::ReplayState;

#[derive(Default)]
pub(in crate::vulkan) struct KeptLines {
    replay: Option<String>,
    identity: Verdicts,
}

impl KeptLines {
    /// Takes the lines that are due from an ending lab.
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

    /// The line of the live `lab`, else the kept one.
    pub(in crate::vulkan) fn take_replay_line(&mut self, lab: Option<&mut Lab>) -> Option<String> {
        lab.and_then(Lab::take_line).or_else(|| self.replay.take())
    }

    /// The line of the live `lab`, else the kept one.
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
