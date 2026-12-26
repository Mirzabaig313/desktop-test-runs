//! What this process cost so far, its CPU time and its resident memory, and the processes a
//! measurement starts, each held to a time.

use std::io::Read as _;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;

use super::LONG;

/// A process that is killed and waited for when this drops, by a failed assertion too.
pub struct Program(pub Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The standard output of `command`, which ends by itself; panics when it has not after [`LONG`].
pub fn bounded_output(command: &mut Command) -> String {
    let child = command.stdout(Stdio::piped()).spawn().expect("it runs");
    let mut program = Program(child);
    let mut output = program.0.stdout.take().expect("piped above");
    let (text_to, text) = mpsc::channel();
    thread::spawn(move || {
        let mut text = String::new();
        let read = output.read_to_string(&mut text).map(|_| text);
        let _ = text_to.send(read);
    });
    let text = text.recv_timeout(LONG).expect("it ends in time");
    text.expect("UTF-8")
}

#[cfg(target_os = "linux")]
mod system {
    use std::ffi::{c_int, c_long};

    /// `struct timespec` of `time.h` on a 64-bit Linux.
    #[repr(C)]
    struct Timespec {
        seconds: i64,
        nanoseconds: c_long,
    }

    unsafe extern "C" {
        /// `int clock_gettime(clockid_t clock, struct timespec *time)`, `time.h`.
        fn clock_gettime(clock: c_int, time: *mut Timespec) -> c_int;
    }

    /// `CLOCK_PROCESS_CPUTIME_ID`, `bits/time.h`.
    const PROCESS_CPU: c_int = 2;

    pub fn cpu_ms() -> f64 {
        let mut time = Timespec {
            seconds: 0,
            nanoseconds: 0,
        };
        // SAFETY: `time` is live and has the layout the function writes.
        assert_eq!(unsafe { clock_gettime(PROCESS_CPU, &raw mut time) }, 0);
        time.seconds as f64 * 1e3 + time.nanoseconds as f64 / 1e6
    }

    /// The number of `field` in `/proc/<pid>/<file>`, in KiB.
    pub fn kib(pid: &str, file: &str, field: &str) -> u64 {
        let text = std::fs::read_to_string(format!("/proc/{pid}/{file}")).expect("the process");
        text.lines()
            .find_map(|line| line.strip_prefix(field)?.strip_prefix(':'))
            .and_then(|rest| rest.trim().strip_suffix(" kB")?.trim().parse().ok())
            .expect("the field")
    }

    pub fn resident_kib() -> u64 {
        kib("self", "status", "VmRSS")
    }

    pub fn peak_kib() -> u64 {
        kib("self", "status", "VmHWM")
    }

    /// The machine's load, so that a reader sees whether something else ran.
    pub fn load() -> String {
        std::fs::read_to_string("/proc/loadavg").expect("Linux has it")
    }
}

#[cfg(target_os = "windows")]
mod system {
    use std::ffi::c_void;

    /// `PROCESS_MEMORY_COUNTERS` of `psapi.h`.
    #[repr(C)]
    #[derive(Default)]
    struct MemoryCounters {
        size: u32,
        page_faults: u32,
        peak_working_set: usize,
        working_set: usize,
        rest: [usize; 6],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        /// Each time is a `FILETIME`: two `u32`, the low half first, in 100 ns.
        fn GetProcessTimes(
            process: *mut c_void,
            created: *mut [u32; 2],
            ended: *mut [u32; 2],
            kernel: *mut [u32; 2],
            user: *mut [u32; 2],
        ) -> i32;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut MemoryCounters,
            size: u32,
        ) -> i32;
    }

    pub fn cpu_ms() -> f64 {
        let mut times = [[0_u32; 2]; 4];
        let [created, ended, kernel, user] = &mut times;
        // SAFETY: the process's own pseudo handle, and four live places for the times.
        let read = unsafe { GetProcessTimes(GetCurrentProcess(), created, ended, kernel, user) };
        assert_ne!(read, 0, "the process's times");
        let ms = |[low, high]: [u32; 2]| ((u64::from(high) << 32) | u64::from(low)) as f64 / 1e4;
        ms(times[2]) + ms(times[3])
    }

    fn memory() -> MemoryCounters {
        let size = size_of::<MemoryCounters>() as u32;
        let mut counters = MemoryCounters {
            size,
            ..MemoryCounters::default()
        };
        // SAFETY: the process's own pseudo handle, and live counters of the size that is named.
        let read = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &raw mut counters, size) };
        assert_ne!(read, 0, "the process's memory");
        counters
    }

    pub fn resident_kib() -> u64 {
        memory().working_set as u64 / 1024
    }

    pub fn peak_kib() -> u64 {
        memory().peak_working_set as u64 / 1024
    }

    pub fn load() -> String {
        "not read on Windows".to_owned()
    }
}

pub use system::*;
