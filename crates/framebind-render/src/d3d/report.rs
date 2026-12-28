//! What the renderer keeps for the frame report: the CPU time of the last frame, and a GPU time
//! from timestamp queries.
//!
//! Each frame writes a disjoint query around two timestamps. They are read when the third frame
//! after it reuses the set, without waiting or flushing. When the data is not there yet, or the
//! counter was disjoint, the last time stays.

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

const QUERY_SETS: usize = 3;

const NS_PER_SECOND: u128 = 1_000_000_000;

struct QuerySet {
    disjoint: ID3D11Query,
    start: ID3D11Query,
    end: ID3D11Query,
    /// A frame wrote it, and it was not read yet.
    written: bool,
}

pub(crate) struct Timing {
    on: bool,
    sets: Vec<QuerySet>,
    /// The set the next frame writes.
    next: usize,
    render_ns: u64,
    gpu_ns: Option<u64>,
}

impl Timing {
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

    pub(crate) fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    pub(crate) fn is_on(&self) -> bool {
        self.on
    }

    pub(crate) fn note_render(&mut self, elapsed: Duration) {
        self.render_ns = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
    }

    pub(crate) fn render_ns(&self) -> u64 {
        self.render_ns
    }

    /// `None` before one was read.
    pub(crate) fn gpu_ns(&self) -> Option<u64> {
        self.gpu_ns
    }

    /// Reads the set this frame reuses, then starts the frame's queries.
    pub(crate) fn begin_frame(&mut self, gpu: &Gpu) {
        if !self.on {
            return;
        }
        self.read(gpu, self.next);
        let set = &self.sets[self.next];
        // SAFETY: the queries are live, and only the renderer uses the context. A timestamp query
        // is only ended, never begun.
        unsafe {
            gpu.context.Begin(&set.disjoint);
            gpu.context.End(&set.start);
        }
    }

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

    /// Keeps the earlier time when the data is not there or the counter was disjoint.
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

pub(crate) fn query(gpu: &Gpu, kind: D3D11_QUERY) -> Result<ID3D11Query, RenderError> {
    let desc = D3D11_QUERY_DESC {
        Query: kind,
        MiscFlags: 0,
    };
    let mut query = None;
    // SAFETY: the description and the out pointer outlive the call.
    unsafe { gpu.device.CreateQuery(&desc, Some(&mut query)) }.map_err(call_error)?;
    made(query)
}

/// Reads `query`'s data without waiting or flushing. Returns whether it was there. The bindings
/// turn `S_FALSE`, "not yet", into success, so this calls through the vtable to see the `HRESULT`.
pub(crate) fn get_data<T>(gpu: &Gpu, query: &ID3D11Query, out: &mut T) -> bool {
    let Ok(size) = u32::try_from(std::mem::size_of::<T>()) else {
        return false;
    };
    // SAFETY: context and query are live, and an `ID3D11Query` is an `ID3D11Asynchronous`. `out`
    // has `size` writable bytes, and `T` is the type this query's data has.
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
