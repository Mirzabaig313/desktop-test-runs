//! The CPU time and memory of this process. Neither call needs a reason in Apple's privacy
//! manifest.

use std::ffi::{c_int, c_long};

/// `RUSAGE_SELF` of `sys/resource.h`: the whole process with its ended threads.
const RUSAGE_SELF: c_int = 0;

/// `struct timeval` of `sys/_types/_timeval.h`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TimeValue {
    seconds: c_long,
    microseconds: i32,
}

/// `struct rusage` of `sys/resource.h`. Only the two times are read.
#[repr(C)]
#[derive(Default)]
struct ResourceUsage {
    user: TimeValue,
    system: TimeValue,
    rest: [c_long; 14],
}

/// `TASK_VM_INFO` of `mach/task_info.h`.
const TASK_VM_INFO: u32 = 22;

/// The 32-bit words of `struct task_vm_info` up to `phys_footprint`, which is at byte 144 of a
/// structure packed to 4 bytes. The kernel fills the revision that fits this count, here revision 1
/// (`TASK_VM_INFO_REV1_COUNT`).
const TASK_VM_INFO_WORDS: usize = 152 / 4;
const FOOTPRINT_WORD: usize = 144 / 4;

const KERN_SUCCESS: c_int = 0;

unsafe extern "C" {
    /// This process's task port. The system sets it before `main`.
    static mach_task_self_: u32;
    fn getrusage(who: c_int, usage: *mut ResourceUsage) -> c_int;
    fn task_info(task: u32, flavor: u32, info: *mut u32, count: *mut u32) -> c_int;
}

/// One reading of the process. `None` for a call the system refused.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Usage {
    /// User and system time since the start, in microseconds.
    pub(crate) cpu_us: Option<u64>,
    /// `phys_footprint`, the memory the system counts against the app.
    pub(crate) footprint_bytes: Option<u64>,
}

impl Usage {
    /// Allocates nothing.
    pub(crate) fn now() -> Usage {
        Usage {
            cpu_us: cpu_us(),
            footprint_bytes: footprint_bytes(),
        }
    }
}

fn cpu_us() -> Option<u64> {
    let mut usage = ResourceUsage::default();
    // SAFETY: `usage` is a live `struct rusage` in the header's layout. The call writes one and
    // keeps no pointer.
    if unsafe { getrusage(RUSAGE_SELF, &mut usage) } != 0 {
        return None;
    }
    let us = |time: TimeValue| {
        let seconds = u64::try_from(time.seconds).ok()?;
        let rest = u64::try_from(time.microseconds).ok()?;
        seconds.checked_mul(1_000_000)?.checked_add(rest)
    };
    us(usage.user)?.checked_add(us(usage.system)?)
}

fn footprint_bytes() -> Option<u64> {
    let mut info = [0_u32; TASK_VM_INFO_WORDS];
    let mut count = u32::try_from(info.len()).ok()?;
    // SAFETY: `info` holds `count` words, aligned to 4 as the packed structure is. The call writes
    // at most that many and keeps no pointer. Nothing writes `mach_task_self_` after `main` began.
    let answer = unsafe { task_info(mach_task_self_, TASK_VM_INFO, info.as_mut_ptr(), &mut count) };
    let filled = usize::try_from(count).ok()? > FOOTPRINT_WORD + 1;
    if answer != KERN_SUCCESS || !filled {
        return None;
    }
    // Little-endian, as every Apple target is.
    Some(u64::from(info[FOOTPRINT_WORD]) | (u64::from(info[FOOTPRINT_WORD + 1]) << 32))
}

const _: () = assert!(std::mem::size_of::<ResourceUsage>() == 144);
