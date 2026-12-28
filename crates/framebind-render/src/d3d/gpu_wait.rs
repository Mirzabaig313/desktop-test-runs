//! Waits for the GPU with an event query: the GPU no longer uses what earlier draws read once
//! `GetData` of the query returns `S_OK`.

use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D11::{D3D11_QUERY_EVENT, ID3D11Query};
use windows::core::BOOL;

use super::device::Gpu;
use super::report::{get_data, query};
use super::{LATENCY_WAIT_MS, call_error};
use crate::backend::RenderError;

/// Direct3D 11 has no bounded wait for a query.
const IDLE_POLL: Duration = Duration::from_micros(50);

pub(crate) fn event_query(gpu: &Gpu) -> Result<ID3D11Query, RenderError> {
    query(gpu, D3D11_QUERY_EVENT)
}

/// Ends `query` after the work queued so far.
pub(crate) fn end_query(gpu: &Gpu, query: &ID3D11Query) {
    // SAFETY: the query is live, and only the renderer uses the context.
    unsafe { gpu.context.End(query) };
}

/// Waits until the GPU has run the work queued before `query` ended. `Ok(false)` is late. The
/// queued work is submitted only when the answer is not there at once. A removed device's queries
/// never answer, so its removal is looked for and returned as the error.
pub(crate) fn wait_for_query(gpu: &Gpu, query: &ID3D11Query) -> Result<bool, RenderError> {
    let answered = || {
        let mut done = BOOL(0);
        get_data(gpu, query, &mut done) && done.as_bool()
    };
    if answered() {
        return Ok(true);
    }
    // SAFETY: only the renderer uses the context.
    unsafe { gpu.context.Flush() };
    let end = Instant::now() + Duration::from_millis(u64::from(LATENCY_WAIT_MS));
    loop {
        if answered() {
            return Ok(true);
        }
        // SAFETY: a getter on the live device.
        unsafe { gpu.device.GetDeviceRemovedReason() }.map_err(call_error)?;
        if Instant::now() >= end {
            return Ok(false);
        }
        std::thread::sleep(IDLE_POLL);
    }
}
