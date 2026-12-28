//! The CPU time that a check run reads (`framebind_host::driver::check`).

/// `utime` plus `stime` of a `/proc/<pid>/stat` line, in clock ticks. Fields are counted after the
/// last `)`, because the command name may contain spaces and parentheses.
pub(crate) fn cpu_ticks(stat: &[u8]) -> Option<u64> {
    let (_, rest) = stat.rsplit_once(|&byte| byte == b')')?;
    let rest = std::str::from_utf8(rest).ok()?;
    // `utime` is the 12th field after the name.
    let mut fields = rest.split_ascii_whitespace().skip(11);
    let utime: u64 = fields.next()?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    utime.checked_add(stime)
}

/// The CPU ticks of this process.
#[cfg(target_os = "linux")]
pub(crate) fn read_cpu_ticks() -> Option<u64> {
    cpu_ticks(&std::fs::read("/proc/self/stat").ok()?)
}

#[cfg(test)]
mod tests;
