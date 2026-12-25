//! The CPU time the check run reads on Windows (`framebind_host::driver::check`): the kernel and
//! user time of `GetProcessTimes`, in ticks of 10 ms.

/// How many units of 100 ns, `GetProcessTimes`'s unit, make one tick of 10 ms.
const UNITS_PER_TICK: u64 = 100_000;

/// The process's CPU time in ticks of 10 ms, from its kernel and user times in units of 100 ns;
/// `None` when their sum does not fit.
pub(crate) fn cpu_ticks_of(kernel_100ns: u64, user_100ns: u64) -> Option<u64> {
    Some(kernel_100ns.checked_add(user_100ns)? / UNITS_PER_TICK)
}

#[cfg(test)]
mod tests;
