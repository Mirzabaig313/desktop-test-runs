//! The CPU time that the check run reads.

/// `GetProcessTimes` counts in units of 100 ns. A tick is 10 ms.
const UNITS_PER_TICK: u64 = 100_000;

/// `None` when the sum overflows.
pub(crate) fn cpu_ticks_of(kernel_100ns: u64, user_100ns: u64) -> Option<u64> {
    Some(kernel_100ns.checked_add(user_100ns)? / UNITS_PER_TICK)
}

#[cfg(test)]
mod tests;
