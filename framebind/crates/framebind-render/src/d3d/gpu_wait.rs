//! Waits for the GPU by an event query (learn.microsoft.com: "How to: Use dynamic resources": the
//! vertices a draw reads are no longer in use once `GetData` of an event query ended after it returns
//! `S_OK`).

use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D11::{D3D11_QUERY_DESC, D3D11_QUERY_EVENT, ID3D11Query};
use windows::core::BOOL;

use super::device::Gpu;
use super::report::get_data;
use super::{LATENCY_WAIT_MS, call_error, made};
use crate::backend::RenderError;

/// How long a wait for the GPU rests between two looks at its event query: Direct3D 11 gives no
/// bounded wait for one.
const IDLE_POLL: Duration = Duration::from_micros(50);

/// An event query, for a wait on the GPU.
pub(crate) fn event_query(gpu: &Gpu) -> Result<ID3D11Query, RenderError> {
    let desc = D3D11_QUERY_DESC {
        Query: D3D11_QUERY_EVENT,
        MiscFlags: 0,
    };
    let mut query = None;
    // SAFETY: the description and the out pointer outlive the call.
    unsafe { gpu.device.CreateQuery(&desc, Some(&mut query)) }.map_err(call_error)?;
    made(query)
}

/// Marks the end of the work queued so far with `query`.
pub(crate) fn end_query(gpu: &Gpu, query: &ID3D11Query) {
    // SAFETY: a live event query on the context the renderer alone uses.
    unsafe { gpu.context.End(query) };
}

/// Waits until the GPU has run the work before `query`'s end, at most [`LATENCY_WAIT_MS`]: `Ok(false)`
/// is late. It submits the queued work only when the answer is not there at once.
///
/// # Errors
/// The removal's `HRESULT` for a removed device, whose queries never answer.
pub(crate) fn wait_for_query(gpu: &Gpu, query: &ID3D11Query) -> Result<bool, RenderError> {
    let answered = || {
        let mut done = BOOL(0);
        get_data(gpu, query, &mut done) && done.as_bool()
    };
    if answered() {
        return Ok(true);
    }
    // SAFETY: the context the renderer alone uses.
    unsafe { gpu.context.Flush() };
    let end = Instant::now() + Duration::from_millis(u64::from(LATENCY_WAIT_MS));
    loop {
        if answered() {
            return Ok(true);
        }
        // SAFETY: a read of the live device's state.
        unsafe { gpu.device.GetDeviceRemovedReason() }.map_err(call_error)?;
        if Instant::now() >= end {
            return Ok(false);
        }
        std::thread::sleep(IDLE_POLL);
    }
}
