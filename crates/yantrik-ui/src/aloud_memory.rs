//! Memory, as `/proc/meminfo` says it: what is there and what is available now.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
}

/// The two figures of a `/proc/meminfo` text, in bytes; `None` when either is missing.
pub fn parse(text: &str) -> Option<Memory> {
    let kb = |key: &str| {
        text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':')?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()).map(|n| n * 1024)
    };
    Some(Memory { total: kb("MemTotal")?, available: kb("MemAvailable")? })
}

/// Now. A machine that cannot say counts as having none available.
pub fn now() -> Memory {
    std::fs::read_to_string("/proc/meminfo").ok().and_then(|t| parse(&t)).unwrap_or(Memory { total: 0, available: 0 })
}
