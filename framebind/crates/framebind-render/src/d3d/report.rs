//! What the Direct3D 11 renderer keeps for the frame report: whether the app asked for one, the render
//! thread's time to encode and present the last frame, and the GPU time of a frame read two frames
//! later from timestamp queries (learn.microsoft.com: "D3D11_QUERY": `TIMESTAMP` and
//! `TIMESTAMP_DISJOINT`; "ID3D11DeviceContext::GetData").
//!
//! Each frame writes one of [`QUERY_SETS`] sets: a disjoint query around two timestamps, at the start
//! and the end of its work. A set is read when the frame two after it begins, with
//! `D3D11_ASYNC_GETDATA_DONOTFLUSH`, so the read never waits and never flushes; a set whose data is not
//! there yet, or whose counter was disjoint, leaves the last time as it was.

use std::time::Duration;

use windows::Win32::Foundation::S_OK;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_ASYNC_GETDATA_DONOTFLUSH, D3D11_QUERY, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT,
    D3D11_QUERY_DESC, D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT, ID3D11Query,
};
use windows::core::Interface;

use super::device::Gpu;
use super::{call_error, made};
use crate::backend::RenderError;

/// The sets of queries the frames take in turn: a frame's set is read two frames later, before the
/// third reuses it.
const QUERY_SETS: usize = 3;

/// Nanoseconds in a second: a timestamp counts ticks of the disjoint query's frequency.
const NS_PER_SECOND: u128 = 1_000_000_000;

/// One frame's queries.
struct QuerySet {
    disjoint: ID3D11Query,
    start: ID3D11Query,
    end: ID3D11Query,
    /// A frame wrote it and it was not read yet.
    written: bool,
}

/// The report's numbers.
pub(crate) struct Timing {
    on: bool,
    sets: Vec<QuerySet>,
    /// The set the next frame writes.
    next: usize,
    render_ns: u64,
    gpu_ns: Option<u64>,
}

impl Timing {
    /// The timing with its query sets made, off.
    pub(crate) fn new(gpu: &Gpu) -> Result<Timing, RenderError> {
        let mut sets = Vec::with_capacity(QUERY_SETS);
        for _ in 0..QUERY_SETS {
            sets.push(QuerySet {
                disjoint: query(gpu, D3D11_QUERY_TIMESTAMP_DISJOINT)?,
                start: query(gpu, D3D11_QUERY_TIMESTAMP)?,
                end: query(gpu, D3D11_QUERY_TIMESTAMP)?,
                written: false,
            });
        }
        Ok(Timing {
            on: false,
            sets,
            next: 0,
            render_ns: 0,
            gpu_ns: None,
        })
    }

    /// Turns the report on or off.
    pub(crate) fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    /// Whether the app asked for a report.
    pub(crate) fn is_on(&self) -> bool {
        self.on
    }

    /// Notes the CPU time of the last frame's encode and present.
    pub(crate) fn note_render(&mut self, elapsed: Duration) {
        self.render_ns = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
    }

    /// The last frame's CPU time, in nanoseconds.
    pub(crate) fn render_ns(&self) -> u64 {
        self.render_ns
    }

    /// The GPU time of the last frame whose queries were read, in nanoseconds; `None` before one was.
    pub(crate) fn gpu_ns(&self) -> Option<u64> {
        self.gpu_ns
    }

    /// With the report on: reads the set the frame about to be drawn reuses, then starts its disjoint
    /// query and writes its start timestamp. Nothing with the report off.
    pub(crate) fn begin_frame(&mut self, gpu: &Gpu) {
        if !self.on {
            return;
        }
        self.read(gpu, self.next);
        let set = &self.sets[self.next];
        // SAFETY: live queries on the context the renderer alone uses; a disjoint query is begun and
        // ended, a timestamp query only ended, as their pages ask.
        unsafe {
            gpu.context.Begin(&set.disjoint);
            gpu.context.End(&set.start);
        }
    }

    /// With the report on: writes the frame's end timestamp and ends its disjoint query.
    pub(crate) fn end_frame(&mut self, gpu: &Gpu) {
        if !self.on {
            return;
        }
        let set = &mut self.sets[self.next];
        // SAFETY: as in `begin_frame`.
        unsafe {
            gpu.context.End(&set.end);
            gpu.context.End(&set.disjoint);
        }
        set.written = true;
        self.next = (self.next + 1) % QUERY_SETS;
    }

    /// Reads set `index` if a frame wrote it and its data is there, keeping the earlier time when it
    /// is not, or when the counter was disjoint.
    fn read(&mut self, gpu: &Gpu, index: usize) {
        let set = &mut self.sets[index];
        if !std::mem::replace(&mut set.written, false) {
            return;
        }
        let mut disjoint = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        let (mut start, mut end) = (0u64, 0u64);
        let read = get_data(gpu, &set.disjoint, &mut disjoint)
            && get_data(gpu, &set.start, &mut start)
            && get_data(gpu, &set.end, &mut end);
        if !read || disjoint.Disjoint.as_bool() || disjoint.Frequency == 0 || end < start {
            return;
        }
        let ns = u128::from(end - start) * NS_PER_SECOND / u128::from(disjoint.Frequency);
        self.gpu_ns = Some(u64::try_from(ns).unwrap_or(u64::MAX));
    }
}

/// A query of `kind`.
fn query(gpu: &Gpu, kind: D3D11_QUERY) -> Result<ID3D11Query, RenderError> {
    let desc = D3D11_QUERY_DESC {
        Query: kind,
        MiscFlags: 0,
    };
    let mut query = None;
    // SAFETY: the description and the out pointer outlive the call.
    unsafe { gpu.device.CreateQuery(&desc, Some(&mut query)) }.map_err(call_error)?;
    made(query)
}

/// Reads `query`'s data into `out` without waiting or flushing: true when it was there (`S_OK`).
/// The bindings fold `S_FALSE`, "not yet", into success, so the call goes through the vtable for its
/// `HRESULT`.
pub(crate) fn get_data<T>(gpu: &Gpu, query: &ID3D11Query, out: &mut T) -> bool {
    let Ok(size) = u32::try_from(std::mem::size_of::<T>()) else {
        return false;
    };
    // SAFETY: `GetData` of the context's vtable, called on the context with a live query (an
    // `ID3D11Query` is an `ID3D11Asynchronous`, its base interface, at the same address) and an out
    // pointer to `size` writable bytes of a `T`, the type the query's page names for its data.
    let result = unsafe {
        (Interface::vtable(&gpu.context).GetData)(
            Interface::as_raw(&gpu.context),
            Interface::as_raw(query),
            std::ptr::from_mut(out).cast(),
            size,
            D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
        )
    };
    result == S_OK
}
