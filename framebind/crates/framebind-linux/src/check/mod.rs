//! The CPU time the check run reads on Linux (`framebind_host::driver::check`): `utime` plus
//! `stime` of `/proc/self/stat`, in clock ticks.

/// `utime` plus `stime` from a `/proc/<pid>/stat` line, in clock ticks, or `None` for a line
/// that is not one. The fields are counted after the last `)`, since the command name in
/// parentheses may hold spaces and parentheses itself.
pub(crate) fn cpu_ticks(stat: &[u8]) -> Option<u64> {
    let close = stat.iter().rposition(|&b| b == b')')?;
    let rest = std::str::from_utf8(&stat[close + 1..]).ok()?;
    // After the name: state, ppid, pgrp, session, tty_nr, tpgid, flags, minflt, cminflt, majflt,
    // cmajflt, then utime and stime.
    let mut fields = rest.split_ascii_whitespace().skip(11);
    let utime: u64 = fields.next()?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    utime.checked_add(stime)
}

/// This process's CPU ticks, from `/proc/self/stat`.
#[cfg(target_os = "linux")]
pub(crate) fn read_cpu_ticks() -> Option<u64> {
    cpu_ticks(&std::fs::read("/proc/self/stat").ok()?)
}

#[cfg(test)]
mod tests;
