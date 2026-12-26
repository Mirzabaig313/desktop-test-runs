//! The allocator of this program: the system's, as a program with no framework has it, or an app's,
//! `ZeroOnFree` over the system's, when [`AS_IN_AN_APP`] is set. Both sides of a run have the same
//! one. The other half of an app's memory on Linux, glibc's fixed mmap threshold, needs no code
//! here: `MALLOC_MMAP_THRESHOLD_=1048576` sets it as the Linux host does. The processes a run starts
//! have the same environment.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, Ordering};

use framebind_host::ZeroOnFree;

const AS_IN_AN_APP: &str = "FRAMEBIND_DIRECT_AS_IN_AN_APP";

static IS_AN_APPS: AtomicBool = AtomicBool::new(false);
static APPS: ZeroOnFree = ZeroOnFree::system();

struct Chosen;

#[global_allocator]
static ALLOCATOR: Chosen = Chosen;

/// Takes the allocator the environment names, before a run's first request.
pub fn choose() {
    let is_an_apps = std::env::var_os(AS_IN_AN_APP).is_some();
    IS_AN_APPS.store(is_an_apps, Ordering::Relaxed);
}

/// What the runs of this program have, for the head of their output.
pub fn choice() -> &'static str {
    if IS_AN_APPS.load(Ordering::Relaxed) {
        "an app's allocator"
    } else {
        "the system's allocator"
    }
}

// SAFETY: both allocators take every block from the system's and give it back there with the layout
// it was made with, so a block may be made by one and freed by the other. The switch is an atomic
// load, which allocates nothing and does not unwind.
unsafe impl GlobalAlloc for Chosen {
    /// # Safety
    /// The caller keeps `GlobalAlloc::alloc`'s contract.
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's duty, passed on.
        unsafe {
            match IS_AN_APPS.load(Ordering::Relaxed) {
                true => APPS.alloc(layout),
                false => System.alloc(layout),
            }
        }
    }

    /// # Safety
    /// The caller keeps `GlobalAlloc::alloc_zeroed`'s contract.
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's duty, passed on.
        unsafe {
            match IS_AN_APPS.load(Ordering::Relaxed) {
                true => APPS.alloc_zeroed(layout),
                false => System.alloc_zeroed(layout),
            }
        }
    }

    /// # Safety
    /// The caller keeps `GlobalAlloc::dealloc`'s contract.
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: the caller's duty, passed on.
        unsafe {
            match IS_AN_APPS.load(Ordering::Relaxed) {
                true => APPS.dealloc(block, layout),
                false => System.dealloc(block, layout),
            }
        }
    }

    /// # Safety
    /// The caller keeps `GlobalAlloc::realloc`'s contract.
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller's duty, passed on.
        unsafe {
            match IS_AN_APPS.load(Ordering::Relaxed) {
                true => APPS.realloc(block, layout, size),
                false => System.realloc(block, layout, size),
            }
        }
    }
}
