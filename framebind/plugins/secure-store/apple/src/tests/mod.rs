//! The half over a fake iPhone, a fake Mac and a fake simulator, and the crate's no-logging scan.

use std::sync::{Arc, mpsc};
use std::time::Duration;

use framebind_core::plugin::{HalfCall, HalfReply, PlatformHalf, PluginError};
use framebind_test::free_spy::FreeSpy;

pub(crate) mod fake;
mod half;
mod logging;
#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod simulator;

/// Sees a block that is freed with a secret in it.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// The half's answer to one call.
pub(crate) fn ask(
    half: &impl PlatformHalf,
    method: u32,
    request: Vec<u8>,
) -> Result<Vec<u8>, PluginError> {
    let (answer_to, answer) = mpsc::sync_channel(1);
    let tell = Arc::new(move |_, result| {
        let _ = answer_to.send(result);
    });
    let reply = HalfReply::new(1, true, Arc::default(), tell);
    half.call(HalfCall::new(1, method, true, request, reply));
    // A hang guard only: the half answers every call.
    let answered = answer.recv_timeout(Duration::from_secs(30));
    answered.expect("the half answers")
}
